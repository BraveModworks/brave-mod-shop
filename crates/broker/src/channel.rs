//! Authenticated guest frames for a trusted, privately bootstrapped connection.
//! Authentication is not authorization: every request still enters the broker.
use crate::{Broker, BrokerResult, ErrorCode, Reply, SessionKey, MAX_FRAME_BYTES};
use bms_sdk::SettingValue;
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::json;

const PREFIX: &[u8; 5] = b"BMSG\x01";
const HEADER: usize = 14;
const TAG: usize = 32;
pub const MAX_PACKET_BYTES: usize = HEADER + MAX_FRAME_BYTES + TAG;
const REQUEST: u8 = 1;
const RESPONSE: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    Closed,
    InvalidPacket,
    Authentication,
    Sequence,
    Internal,
}

fn seal(
    key: &hmac::Key,
    direction: u8,
    sequence: u64,
    body: &[u8],
) -> Result<Vec<u8>, ChannelError> {
    if body.is_empty() || body.len() > MAX_FRAME_BYTES || sequence == 0 {
        return Err(ChannelError::InvalidPacket);
    }
    let mut packet = Vec::with_capacity(HEADER + body.len() + TAG);
    packet.extend_from_slice(PREFIX);
    packet.push(direction);
    packet.extend_from_slice(&sequence.to_le_bytes());
    packet.extend_from_slice(body);
    let tag = hmac::sign(key, &packet);
    packet.extend_from_slice(tag.as_ref());
    Ok(packet)
}

fn open<'a>(
    key: &hmac::Key,
    direction: u8,
    sequence: u64,
    packet: &'a [u8],
) -> Result<&'a [u8], ChannelError> {
    if packet.len() <= HEADER + TAG || packet.len() > MAX_PACKET_BYTES {
        return Err(ChannelError::InvalidPacket);
    }
    let (signed, tag) = packet.split_at(packet.len() - TAG);
    hmac::verify(key, signed, tag).map_err(|_| ChannelError::Authentication)?;
    if &signed[..5] != PREFIX || signed[5] != direction {
        return Err(ChannelError::InvalidPacket);
    }
    let received = u64::from_le_bytes(signed[6..HEADER].try_into().expect("fixed header"));
    if sequence == 0 || received != sequence {
        return Err(ChannelError::Sequence);
    }
    Ok(&signed[HEADER..])
}

fn reply_bytes(result: BrokerResult<Reply>) -> Vec<u8> {
    let value = match result {
        Ok(Reply::Accepted) => json!({"ok":true,"kind":"accepted"}),
        Ok(Reply::Layout(snapshot)) => json!({"ok":true,"kind":"layout","snapshot":snapshot}),
        Ok(Reply::Rows(snapshot)) => json!({"ok":true,"kind":"rows","snapshot":snapshot}),
        Ok(Reply::Setting(SettingValue::Boolean(v))) => {
            json!({"ok":true,"kind":"setting","value":v})
        }
        Ok(Reply::Setting(SettingValue::Integer(v))) => {
            json!({"ok":true,"kind":"setting","value":v})
        }
        Err(code) => json!({"ok":false,"error":code}),
    };
    value.to_string().into_bytes()
}

/// Host endpoint for one broker session. Not Clone or Debug. Never give the
/// bootstrap to an unverified peer, log it, or pass it in arguments/environment.
/// Fresh key per connection; a transport must close/revoke on EOF or timeout.
pub struct HostChannel {
    key: hmac::Key,
    session: SessionKey,
    next: u64,
    closed: bool,
}

impl HostChannel {
    pub fn new(session: SessionKey) -> Result<(Self, [u8; 32]), ChannelError> {
        let mut material = [0; 32];
        SystemRandom::new()
            .fill(&mut material)
            .map_err(|_| ChannelError::Internal)?;
        Ok((
            Self {
                key: hmac::Key::new(hmac::HMAC_SHA256, &material),
                session,
                next: 1,
                closed: false,
            },
            material,
        ))
    }

    pub fn close(&mut self, broker: &mut Broker) -> BrokerResult<()> {
        self.closed = true;
        match broker.revoke(self.session) {
            Ok(()) | Err(ErrorCode::ModDisabled) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Verify the bounded envelope before dispatch. Authentication/framing/
    /// sequence failure is fatal and revokes the scoped session. The same
    /// authenticated request cannot be replayed under the same connection.
    pub fn receive(
        &mut self,
        broker: &mut Broker,
        packet: &[u8],
        now_ms: u64,
    ) -> Result<Vec<u8>, ChannelError> {
        if self.closed {
            return Err(ChannelError::Closed);
        }
        let body = match open(&self.key, REQUEST, self.next, packet) {
            Ok(body) => body,
            Err(error) => {
                self.close(broker).map_err(|_| ChannelError::Internal)?;
                return Err(error);
            }
        };
        let Some(next) = self.next.checked_add(1) else {
            self.close(broker).map_err(|_| ChannelError::Internal)?;
            return Err(ChannelError::Sequence);
        };
        let response = reply_bytes(broker.dispatch(self.session, body, now_ms));
        let result = seal(&self.key, RESPONSE, self.next, &response);
        self.next = next;
        if result.is_err() {
            self.close(broker).map_err(|_| ChannelError::Internal)?;
        }
        result
    }
}

/// Guest protocol endpoint. One outstanding request; reply MAC and direction
/// must match its sequence. The key authenticates the connection, not the mod's
/// intentions or its eligibility to access any particular capability.
pub struct GuestChannel {
    key: hmac::Key,
    next: u64,
    pending: bool,
    closed: bool,
}
impl GuestChannel {
    pub fn from_bootstrap(material: &[u8; 32]) -> Self {
        Self {
            key: hmac::Key::new(hmac::HMAC_SHA256, material),
            next: 1,
            pending: false,
            closed: false,
        }
    }

    pub fn request(&mut self, body: &[u8]) -> Result<Vec<u8>, ChannelError> {
        if self.closed {
            return Err(ChannelError::Closed);
        }
        if self.pending || self.next == u64::MAX {
            self.closed = true;
            return Err(ChannelError::Sequence);
        }
        let packet = seal(&self.key, REQUEST, self.next, body)?;
        self.pending = true;
        Ok(packet)
    }

    pub fn response<'a>(&mut self, packet: &'a [u8]) -> Result<&'a [u8], ChannelError> {
        if self.closed {
            return Err(ChannelError::Closed);
        }
        if !self.pending {
            self.closed = true;
            return Err(ChannelError::Sequence);
        }
        match open(&self.key, RESPONSE, self.next, packet) {
            Ok(body) => {
                self.next += 1;
                self.pending = false;
                Ok(body)
            }
            Err(error) => {
                self.closed = true;
                Err(error)
            }
        }
    }
}
