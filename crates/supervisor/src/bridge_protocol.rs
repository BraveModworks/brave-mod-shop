//! Bounded, authenticated control and tab-group frames.
use crate::tab_package_offer::TabPackageOffer;
use bms_broker::tab_group_values::{Decision, Frame, CAPTURE_BYTES};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};

const MAGIC: &[u8; 4] = b"BMSB";
const VERSION: u8 = 1;
pub(crate) const HEADER_LEN: usize = 32;
pub const FRAME_LEN: usize = 64;
const TAG_LEN: usize = FRAME_LEN - HEADER_LEN;
const CAPTURE: u8 = 7;
const DECISION: u8 = 8;
const OFFER: u8 = 10;
pub(crate) const MAX_MESSAGE_BYTES: usize = FRAME_LEN + CAPTURE_BYTES;

pub enum BridgeMessage {
    Control(Control),
    Capture(Box<Frame>),
    Decision(Decision),
    PackageOffer(TabPackageOffer),
}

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
    Activate = 9,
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
            9 => Self::Activate,
            _ => return None,
        })
    }
    fn sender(self) -> Role {
        match self {
            Self::Ping | Self::Stop | Self::Activate => Role::Host,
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

    pub(crate) fn received_sequence(&self) -> u64 {
        self.received
    }

    pub fn encode(&mut self, control: Control) -> Result<[u8; FRAME_LEN], ProtocolError> {
        let frame = self.header(control as u8, control.sender())?;
        let mut output = [0; FRAME_LEN];
        output[..HEADER_LEN].copy_from_slice(&frame);
        let tag = hmac::sign(&self.key, &frame);
        output[HEADER_LEN..].copy_from_slice(tag.as_ref());
        Ok(output)
    }

    pub fn encode_message(&mut self, message: BridgeMessage) -> Result<Vec<u8>, ProtocolError> {
        let (header, bytes) = match message {
            BridgeMessage::Control(control) => return self.encode(control).map(Vec::from),
            BridgeMessage::Capture(frame) => (
                self.header(CAPTURE, Role::Adapter)?,
                frame.to_wire().to_vec(),
            ),
            BridgeMessage::Decision(decision) => (
                self.header(DECISION, Role::Host)?,
                decision.to_wire().to_vec(),
            ),
            BridgeMessage::PackageOffer(offer) => {
                (self.header(OFFER, Role::Host)?, offer.to_wire().to_vec())
            }
        };
        let mut wire = Vec::with_capacity(FRAME_LEN + bytes.len());
        wire.extend_from_slice(&header);
        wire.extend_from_slice(&bytes);
        let tag = hmac::sign(&self.key, &wire);
        wire.extend_from_slice(tag.as_ref());
        Ok(wire)
    }

    fn header(&mut self, message: u8, sender: Role) -> Result<[u8; HEADER_LEN], ProtocolError> {
        if self.closed {
            return Err(ProtocolError::Closed);
        }
        if sender != self.role {
            self.close();
            return Err(ProtocolError::WrongDirection);
        }
        let Some(seq) = self.sent.checked_add(1) else {
            self.close();
            return Err(ProtocolError::SequenceExhausted);
        };
        let mut frame = [0; HEADER_LEN];
        frame[..4].copy_from_slice(MAGIC);
        frame[4] = VERSION;
        frame[5] = self.role.wire();
        frame[6] = message;
        // Byte 7 is reserved, must remain zero.
        frame[8..24].copy_from_slice(&self.session);
        frame[24..32].copy_from_slice(&seq.to_be_bytes());
        self.sent = seq;
        Ok(frame)
    }

    pub fn decode(&mut self, frame: &[u8]) -> Result<Control, ProtocolError> {
        if frame.len() != FRAME_LEN {
            if self.closed {
                return Err(ProtocolError::Closed);
            }
            self.close();
            return Err(ProtocolError::BadLength);
        }
        match self.decode_message(frame)? {
            BridgeMessage::Control(control) => Ok(control),
            _ => unreachable!("value messages have a different fixed size"),
        }
    }

    pub fn decode_message(&mut self, frame: &[u8]) -> Result<BridgeMessage, ProtocolError> {
        if self.closed {
            return Err(ProtocolError::Closed);
        }
        let result = self.decode_inner(frame);
        if result.is_err() {
            self.close();
        }
        result
    }

    fn decode_inner(&mut self, frame: &[u8]) -> Result<BridgeMessage, ProtocolError> {
        if !(FRAME_LEN..=MAX_MESSAGE_BYTES).contains(&frame.len()) {
            return Err(ProtocolError::BadLength);
        }
        let (signed, tag) = frame.split_at(frame.len() - TAG_LEN);
        hmac::verify(&self.key, signed, tag).map_err(|_| ProtocolError::BadAuthentication)?;
        if &frame[..4] != MAGIC || frame[4] != VERSION || frame[7] != 0 {
            return Err(ProtocolError::BadHeader);
        }
        if frame[8..24] != self.session {
            return Err(ProtocolError::WrongSession);
        }
        if frame[5] != self.role.peer().wire() {
            return Err(ProtocolError::WrongDirection);
        }
        let payload = &signed[HEADER_LEN..];
        let message = match frame[6] {
            CAPTURE if self.role == Role::Host => BridgeMessage::Capture(Box::new(
                Frame::from_wire(payload.try_into().map_err(|_| ProtocolError::BadLength)?),
            )),
            DECISION if self.role == Role::Adapter => BridgeMessage::Decision(Decision::from_wire(
                payload.try_into().map_err(|_| ProtocolError::BadLength)?,
            )),
            OFFER if self.role == Role::Adapter => {
                BridgeMessage::PackageOffer(TabPackageOffer::from_wire(
                    payload.try_into().map_err(|_| ProtocolError::BadLength)?,
                )?)
            }
            CAPTURE | DECISION | OFFER => return Err(ProtocolError::WrongDirection),
            value => {
                let control = Control::from_byte(value).ok_or(ProtocolError::UnknownControl)?;
                if !payload.is_empty() {
                    return Err(ProtocolError::BadLength);
                }
                if control.sender() != self.role.peer() {
                    return Err(ProtocolError::WrongDirection);
                }
                BridgeMessage::Control(control)
            }
        };
        let seq = u64::from_be_bytes(frame[24..32].try_into().expect("fixed header"));
        let expected = self
            .received
            .checked_add(1)
            .ok_or(ProtocolError::SequenceExhausted)?;
        if seq != expected {
            return Err(ProtocolError::WrongSequence);
        }
        self.received = seq;
        Ok(message)
    }
}
