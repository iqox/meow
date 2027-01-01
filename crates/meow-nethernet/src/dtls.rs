use std::fmt;
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::Instant;

use dimpl::{Config, Dtls};
use str0m::crypto::dtls::{
    DtlsCert, DtlsImplError, DtlsInstance, DtlsOutput, DtlsProvider, DtlsVersion, ProtocolVersion,
};
use str0m::crypto::{CryptoError, CryptoProvider, from_feature_flags};

static CHECKED_ONCE: LazyLock<Arc<CryptoProvider>> = LazyLock::new(|| {
    let complete = from_feature_flags();
    Arc::new(CryptoProvider {
        dtls_provider: Box::leak(Box::new(CheckedOnce {
            original: complete.dtls_provider,
            checked: OnceLock::new(),
        })),
        ..complete
    })
});

pub(crate) fn crypto() -> Arc<CryptoProvider> {
    Arc::clone(&CHECKED_ONCE)
}

#[derive(Debug)]
struct CheckedOnce {
    original: &'static dyn DtlsProvider,
    checked: OnceLock<(Option<usize>, Arc<Config>)>,
}

impl CheckedOnce {
    fn config(&self, mtu: Option<usize>) -> Result<Arc<Config>, CryptoError> {
        if let Some((_, config)) = self.checked.get().filter(|(known, _)| *known == mtu) {
            return Ok(Arc::clone(config));
        }
        let mut builder = Config::builder().use_server_cookie(false);
        if let Some(mtu) = mtu {
            builder = builder.mtu(mtu);
        }
        let config = builder
            .build()
            .map_err(|err| CryptoError::Other(err.to_string()))?;
        let config = Arc::new(config);
        let _ = self.checked.set((mtu, Arc::clone(&config)));
        Ok(config)
    }
}

impl DtlsProvider for CheckedOnce {
    fn generate_certificate(&self) -> Option<DtlsCert> {
        self.original.generate_certificate()
    }

    fn new_dtls(
        &self,
        cert: &DtlsCert,
        now: Instant,
        version: DtlsVersion,
        mtu: Option<usize>,
    ) -> Result<Box<dyn DtlsInstance>, CryptoError> {
        let start = match version {
            DtlsVersion::Dtls12 => Dtls::new_12,
            DtlsVersion::Dtls13 => Dtls::new_13,
            DtlsVersion::Auto => Dtls::new_auto,
            _ => return self.original.new_dtls(cert, now, version, mtu),
        };
        Ok(Box::new(Link(start(self.config(mtu)?, cert.clone(), now))))
    }
}

struct Link(Dtls);

impl fmt::Debug for Link {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Link").finish_non_exhaustive()
    }
}

impl DtlsInstance for Link {
    fn set_active(&mut self, active: bool) {
        self.0.set_active(active);
    }

    fn handle_packet(&mut self, packet: &[u8]) -> Result<(), DtlsImplError> {
        self.0.handle_packet(packet)
    }

    fn poll_output<'a>(&mut self, buffer: &'a mut [u8]) -> DtlsOutput<'a> {
        self.0.poll_output(buffer)
    }

    fn handle_timeout(&mut self, now: Instant) -> Result<(), DtlsImplError> {
        self.0.handle_timeout(now)
    }

    fn send_application_data(&mut self, data: &[u8]) -> Result<usize, DtlsImplError> {
        self.0.send_application_data(data)
    }

    fn is_active(&self) -> bool {
        self.0.is_active()
    }

    fn protocol_version(&self) -> Option<ProtocolVersion> {
        self.0.protocol_version()
    }

    fn is_closing(&self) -> bool {
        self.0.is_closing()
    }

    fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    fn close(&mut self) -> Result<(), DtlsImplError> {
        self.0.close()
    }
}
