//! Authenticated package and lifecycle exchange on an independently attested
//! private byte stream. Authentication keys never appear in launch arguments.
use crate::{
    tab_package_offer::OFFER_BYTES, BridgeEndpoint, BridgeMessage, Control, Role, TabPackageOffer,
    FRAME_LEN,
};
use std::io::{self, Read, Write};

pub(crate) struct RuntimeTabChannel<T> {
    stream: T,
    endpoint: BridgeEndpoint,
}

pub(crate) struct GrantedPackage {
    pub offer: TabPackageOffer,
    pub bytes: Vec<u8>,
}

impl<T: Read + Write> RuntimeTabChannel<T> {
    /// Call only after independently establishing the actual OS peer.
    pub(crate) fn host(mut stream: T) -> io::Result<Self> {
        let (session, mut key) = crate::generate_material()
            .map_err(|_| io::Error::other("OS random source unavailable"))?;
        let endpoint = BridgeEndpoint::new(Role::Host, session, &key);
        let sent = stream
            .write_all(&session)
            .and_then(|()| stream.write_all(&key));
        key.fill(0);
        sent?;
        stream.flush()?;
        Ok(Self { stream, endpoint })
    }

    /// The caller has independently attested the supervisor's process.
    pub(crate) fn adapter(mut stream: T) -> io::Result<Self> {
        let mut session = [0; 16];
        let mut key = [0; 32];
        stream.read_exact(&mut session)?;
        let endpoint = stream
            .read_exact(&mut key)
            .map(|()| BridgeEndpoint::new(Role::Adapter, session, &key));
        key.fill(0);
        Ok(Self {
            stream,
            endpoint: endpoint?,
        })
    }

    pub(crate) fn send(&mut self, control: Control) -> io::Result<()> {
        let frame = self.endpoint.encode(control).map_err(invalid)?;
        let result = self
            .stream
            .write_all(&frame)
            .and_then(|()| self.stream.flush());
        self.finish(result)
    }

    pub(crate) fn expect(&mut self, expected: Control) -> io::Result<()> {
        let result = (|| {
            let mut frame = [0; FRAME_LEN];
            self.stream.read_exact(&mut frame)?;
            if self.endpoint.decode(&frame).map_err(invalid)? != expected {
                return Err(io::Error::other(
                    "unexpected authenticated lifecycle control",
                ));
            }
            Ok(())
        })();
        self.finish(result)
    }

    pub(crate) fn send_package(&mut self, offer: TabPackageOffer, bytes: &[u8]) -> io::Result<()> {
        let result = (|| {
            offer.verify(bytes).map_err(invalid_package)?;
            let packet = self
                .endpoint
                .encode_message(BridgeMessage::PackageOffer(offer))
                .map_err(invalid)?;
            self.stream.write_all(&packet)?;
            self.stream.write_all(bytes)?;
            self.stream.flush()
        })();
        self.finish(result)
    }

    pub(crate) fn receive_package(&mut self) -> io::Result<GrantedPackage> {
        let result = (|| {
            let mut frame = [0; FRAME_LEN + OFFER_BYTES];
            self.stream.read_exact(&mut frame)?;
            let BridgeMessage::PackageOffer(offer) =
                self.endpoint.decode_message(&frame).map_err(invalid)?
            else {
                return Err(io::Error::other("expected authenticated package offer"));
            };
            // The authenticated offer decoder enforces the allocation bound
            // and regular scope before we read a single package byte.
            let mut bytes = vec![0; offer.length()];
            self.stream.read_exact(&mut bytes)?;
            offer.verify(&bytes).map_err(invalid_package)?;
            Ok(GrantedPackage { offer, bytes })
        })();
        self.finish(result)
    }

    fn finish<U>(&mut self, result: io::Result<U>) -> io::Result<U> {
        if result.is_err() {
            self.endpoint.close();
        }
        result
    }
}

#[cfg(all(windows, feature = "isolated-tab-preview"))]
impl RuntimeTabChannel<crate::activation_pipe::ActivationPipe<'_>> {
    /// Share a single deadline across the Stop frame and its authenticated
    /// restoration acknowledgment; transport errors retire the endpoint.
    pub(crate) fn stop_by(&mut self, deadline: std::time::Instant) -> io::Result<()> {
        self.stream.shorten_deadline(deadline);
        self.send(Control::Stop)?;
        self.expect(Control::Stopped)
    }
}

fn invalid(_: crate::ProtocolError) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid authenticated preview frame",
    )
}

fn invalid_package(_: bms_broker::native_command_runtime::RuntimeError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "approved tab package refused")
}

#[cfg(test)]
mod tests;
