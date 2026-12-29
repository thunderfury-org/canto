use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::watch;

use crate::config::WebSettings;
use crate::control::{GatewayControlHandle, LogRingBuffer};
use crate::web::auth_store::AuthStore;
use crate::web::studio::model::now_rfc3339;
use crate::web::studio::{
    NodeSourceManager, ProfileCompiler, ProfileStore, SourceStore, TemplateStore,
};

#[derive(Clone, Debug)]
pub struct StudioServices {
    pub sources: Arc<SourceStore>,
    pub templates: Arc<TemplateStore>,
    pub profiles: Arc<ProfileStore>,
    pub compiler: Arc<ProfileCompiler>,
    pub source_manager: Arc<NodeSourceManager>,
    pub http: reqwest::Client,
}

impl StudioServices {
    pub fn load(work_dir: &PathBuf) -> Self {
        let sources = match SourceStore::load(work_dir) {
            Ok(store) => store,
            Err(err) => {
                tracing::warn!(
                    "Failed to load node sources from {}: {err}; starting empty",
                    work_dir.display()
                );
                SourceStore::empty(work_dir)
            }
        };
        let templates = match TemplateStore::load(work_dir) {
            Ok(store) => store,
            Err(err) => {
                tracing::warn!(
                    "Failed to load templates from {}: {err}; starting empty",
                    work_dir.display()
                );
                TemplateStore::empty(work_dir)
            }
        };
        let profiles = match ProfileStore::load(work_dir) {
            Ok(store) => store,
            Err(err) => {
                tracing::warn!(
                    "Failed to load profiles from {}: {err}; starting empty",
                    work_dir.display()
                );
                ProfileStore::empty(work_dir)
            }
        };
        let sources = Arc::new(sources);
        let templates = Arc::new(templates);
        let profiles = Arc::new(profiles);
        let compiler = Arc::new(ProfileCompiler::new(
            Arc::clone(&templates),
            Arc::clone(&sources),
            Arc::clone(&profiles),
        ));
        let http = reqwest::Client::new();
        let source_manager = Arc::new(NodeSourceManager::new(Arc::clone(&sources), http.clone()));
        Self {
            sources,
            templates,
            profiles,
            compiler,
            source_manager,
            http,
        }
    }
}

#[derive(Clone)]
pub struct WebState {
    pub settings: Arc<WebSettings>,
    pub work_dir: PathBuf,
    pub auth: Arc<AuthStore>,
    pub studio: Option<StudioServices>,
    pub gateway: Option<GatewayControlHandle>,
    pub log_buffer: Arc<LogRingBuffer>,
    pub shutdown_rx: watch::Receiver<bool>,
    pub started_at: Instant,
    pub started_at_rfc3339: String,
}

impl std::fmt::Debug for WebState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebState")
            .field("settings", &self.settings)
            .field("work_dir", &self.work_dir)
            .field("auth", &self.auth)
            .field("studio_enabled", &self.studio.is_some())
            .field("gateway_attached", &self.gateway.is_some())
            .field("started_at_rfc3339", &self.started_at_rfc3339)
            .finish()
    }
}

impl WebState {
    pub fn new(settings: WebSettings, work_dir: PathBuf) -> Self {
        Self::with_gateway(settings, work_dir, None)
    }

    pub fn with_gateway(
        settings: WebSettings,
        work_dir: PathBuf,
        gateway: Option<GatewayControlHandle>,
    ) -> Self {
        let auth = Arc::new(AuthStore::load(work_dir.clone(), &settings));
        let studio = settings.studio.then(|| StudioServices::load(&work_dir));
        let log_buffer = gateway
            .as_ref()
            .map(GatewayControlHandle::log_buffer)
            .unwrap_or_else(|| Arc::new(LogRingBuffer::default()));
        let (_tx, shutdown_rx) = watch::channel(false);
        Self {
            settings: Arc::new(settings),
            work_dir,
            auth,
            studio,
            gateway,
            log_buffer,
            shutdown_rx,
            started_at: Instant::now(),
            started_at_rfc3339: now_rfc3339(),
        }
    }

    pub fn with_log_buffer(mut self, log_buffer: Arc<LogRingBuffer>) -> Self {
        self.log_buffer = log_buffer;
        self
    }

    pub fn with_shutdown_rx(mut self, shutdown_rx: watch::Receiver<bool>) -> Self {
        self.shutdown_rx = shutdown_rx;
        self
    }

    pub fn studio(&self) -> Option<&StudioServices> {
        self.studio.as_ref()
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }
}
