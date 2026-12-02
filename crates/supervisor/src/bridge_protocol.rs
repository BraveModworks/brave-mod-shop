//! Bounded, authenticated control frames for a future first-party bridge.
//! No transport, peer process attestation, key distribution, browser data,
//! arbitrary commands or native loading are implemented here.
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};

const MAGIC: &[u8; 4] = b"BMSB";
const VERSION: u8 = 1;
const HEADER_LEN: usize = 32;
pub const FRAME_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Adapter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Control {
    Ping = 1,
    Stop = 2,
    Ready = 3,
    Pong = 4,
    Stopped = 5,
    Fault = 6,
}

impl Control {
    fn from_byte(value: u8) -> Option<Self> {
        Some(match value {
            1 => Self::Ping,
            2 => Self::Stop,
            3 => Self::Ready,
            4 => Self::Pong,
            5 => Self::Stopped,
            6 => Self::Fault,
            _ => return None,
        })
    }
    fn sender(self) -> Role {
        match self {
            Self::Ping | Self::Stop => Role::Host,
            _ => Role::Adapter,
        }
    }
}
impl Role {
    fn wire(self) -> u8 {
        match self {
            Self::Host => 1,
            Self::Adapter => 2,
        }
    }
    fn peer(self) -> Self {
        match self {
            Self::Host => Self::Adapter,
            Self::Adapter => Self::Host,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError {
    Closed,
    BadLength,
    BadAuthentication,
    BadHeader,
    WrongSession,
    WrongDirection,
    UnknownControl,
    WrongSequence,
    SequenceExhausted,
}

/// Generate independent per-session material using the OS RNG. The trusted
/// host must convey the key through an independently authenticated private
/// mechanism, never command lines, environment variables or logs.
pub fn generate_material() -> Result<([u8; 16], [u8; 32]), ring::error::Unspecified> {
    let rng = SystemRandom::new();
    let mut session = [0; 16];
    let mut key = [0; 32];
    rng.fill(&mut session)?;
    rng.fill(&mut key)?;
    Ok((session, key))
}

/// One endpoint of one freshly keyed, ordered connection. Not Clone or Debug.
/// Any invalid receive permanently closes this endpoint. Reconnect with new
/// independent material, never reset counters under the same session/key.
pub struct BridgeEndpoint {
    role: Role,
    session: [u8; 16],
    key: hmac::Key,
    sent: u64,
    received: u64,
    closed: bool,
}
impl BridgeEndpoint {
    pub fn new(role: Role, session: [u8; 16], key: &[u8; 32]) -> Self {
        Self {
            role,
            session,
            key: hmac::Key::new(hmac::HMAC_SHA256, key),
            sent: 0,
            received: 0,
            closed: false,
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }
    pub fn close(&mut self) {
        self.closed = true;
    }

    pub fn encode(&mut self, control: Control) -> Result<[u8; FRAME_LEN], ProtocolError> {
        if self.closed {
            return Err(ProtocolError::Closed);
        }
        if control.sender() != self.role {
            self.close();
            return Err(ProtocolError::WrongDirection);
        }
        let Some(seq) = self.sent.checked_add(1) else {
            self.close();
            return Err(ProtocolError::SequenceExhausted);
        };
        let mut frame = [0u8; FRAME_LEN];
        frame[..4].copy_from_slice(MAGIC);
        frame[4] = VERSION;
        frame[5] = self.role.wire();
        frame[6] = control as u8;
        // Byte 7 is reserved, must remain zero.
        frame[8..24].copy_from_slice(&self.session);
        frame[24..32].copy_from_slice(&seq.to_be_bytes());
        let tag = hmac::sign(&self.key, &frame[..HEADER_LEN]);
        frame[HEADER_LEN..].copy_from_slice(tag.as_ref());
        self.sent = seq;
        Ok(frame)
    }

    pub fn decode(&mut self, frame: &[u8]) -> Result<Control, ProtocolError> {
        if self.closed {
            return Err(ProtocolError::Closed);
        }
        let result = self.decode_inner(frame);
        if result.is_err() {
            self.close();
        }
        result
    }

    fn decode_inner(&mut self, frame: &[u8]) -> Result<Control, ProtocolError> {
        if frame.len() != FRAME_LEN {
            return Err(ProtocolError::BadLength);
        }
        // Authenticate the entire fixed header before interpreting fields.
        hmac::verify(&self.key, &frame[..HEADER_LEN], &frame[HEADER_LEN..])
            .map_err(|_| ProtocolError::BadAuthentication)?;
        if &frame[..4] != MAGIC || frame[4] != VERSION || frame[7] != 0 {
            return Err(ProtocolError::BadHeader);
        }
        if frame[8..24] != self.session {
            return Err(ProtocolError::WrongSession);
        }
        if frame[5] != self.role.peer().wire() {
            return Err(ProtocolError::WrongDirection);
        }
        let control = Control::from_byte(frame[6]).ok_or(ProtocolError::UnknownControl)?;
        if control.sender() != self.role.peer() {
            return Err(ProtocolError::WrongDirection);
        }
        let seq = u64::from_be_bytes(frame[24..32].try_into().expect("fixed header"));
        let expected = self
            .received
            .checked_add(1)
            .ok_or(ProtocolError::SequenceExhausted)?;
        if seq != expected {
            return Err(ProtocolError::WrongSequence);
        }
        self.received = seq;
        Ok(control)
    }
}
