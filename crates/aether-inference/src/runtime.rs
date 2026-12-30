use super::*;
use aether_core::Config;
use std::time::Instant;

pub enum RuntimeBackend {
    Ollama(Box<Ollama>),
    #[cfg(feature = "native-llama")]
    Native(Box<native::Native>),
}
impl RuntimeBackend {
    pub fn new(c: &Config) -> Result<Self> {
        c.validate()?;
        match c.inference.backend.as_str() {
            "ollama" => Ok(Self::Ollama(Box::new(Ollama::new(c)?))),
            #[cfg(feature = "native-llama")]
            "native" => Ok(Self::Native(Box::new(native::Native::new(c)?))),
            _ => anyhow::bail!("native backend disabled; build with --features native-llama"),
        }
    }
    pub fn discover_until(&mut self, end: Instant, cancel: Cancellation) -> Result<Metadata> {
        match self {
            Self::Ollama(o) => o.discover_until(end, cancel),
            #[cfg(feature = "native-llama")]
            Self::Native(n) => n.load(end, &cancel),
        }
    }
    pub fn inspect(&mut self) -> Result<serde_json::Value> {
        match self {
            #[cfg(feature = "native-llama")]
            Self::Native(n) => {
                n.backend_metadata()?;
                Ok(n.info.clone())
            }
            _ => anyhow::bail!("select native backend"),
        }
    }
    pub fn configure(&mut self, c: &Config) -> Result<()> {
        c.validate()?;
        match self {
            #[cfg(feature = "native-llama")]
            Self::Native(n) => n.configure(c),
            _ => anyhow::bail!("reconfiguration requires native backend"),
        }
    }
    fn inner(&self) -> &dyn Backend {
        match self {
            Self::Ollama(o) => o.as_ref(),
            #[cfg(feature = "native-llama")]
            Self::Native(n) => n.as_ref(),
        }
    }
    fn inner_mut(&mut self) -> &mut dyn Backend {
        match self {
            Self::Ollama(o) => o.as_mut(),
            #[cfg(feature = "native-llama")]
            Self::Native(n) => n.as_mut(),
        }
    }
}
impl Backend for RuntimeBackend {
    fn invalidate(&mut self) {
        self.inner_mut().invalidate()
    }
    fn health_check(&self) -> Result<String> {
        self.inner().health_check()
    }
    fn list_models(&self) -> Result<Vec<Model>> {
        self.inner().list_models()
    }
    fn backend_metadata(&mut self) -> Result<Metadata> {
        self.inner_mut().backend_metadata()
    }
    fn residency(&self) -> Residency {
        self.inner().residency()
    }
    fn residency_until(&self, d: Instant, c: &Cancellation) -> Residency {
        self.inner().residency_until(d, c)
    }
    fn generate(&mut self, r: &Request<'_>) -> Result<Response> {
        self.inner_mut().generate(r)
    }
    fn controlled(&mut self, r: &Request<'_>, d: &mut Delivery<'_>) -> Result<Response> {
        self.inner_mut().controlled(r, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Config {
        Config::load(None, |_| None, &[], false).unwrap().0
    }
    #[test]
    fn selection_is_explicit() {
        let mut c = config();
        assert!(matches!(
            RuntimeBackend::new(&c),
            Ok(RuntimeBackend::Ollama(_))
        ));
        c.inference.backend = "unknown".into();
        assert!(c.validate().is_err());
        c.inference.backend = "native".into();
        c.inference.base_url.clear();
        assert!(Ollama::new(&c).is_err());
        assert!(c.validate().is_ok());
        let msg = RuntimeBackend::new(&c).err().unwrap().to_string();
        assert!(msg.contains(if cfg!(feature = "native-llama") {
            "GGUF"
        } else {
            "disabled"
        }));
    }
    #[test]
    fn cpu_and_scope_validation() {
        let mut c = config();
        c.inference.backend = "native".into();
        for (prompt, batch, micro) in [(Some(0), 64, 32), (None, 1, 2), (Some(4), 0, 0)] {
            c.native.threads_batch = prompt;
            c.native.batch_size = batch;
            c.native.micro_batch_size = micro;
            assert!(c.validate().is_err());
        }
        c.native.batch_size = 64;
        c.native.micro_batch_size = 32;
        c.native.prefix_cache = true;
        assert!(c.validate().is_err());
        c.native.reuse_scope = "one".into();
        assert!(c.validate().is_ok());
        c.inference.temperature = 0.5;
        assert!(c.validate().is_err());
        c.inference.temperature = 0.;
        c.native.gpu_layers = 1;
        assert!(c.validate().is_err());
    }
}
