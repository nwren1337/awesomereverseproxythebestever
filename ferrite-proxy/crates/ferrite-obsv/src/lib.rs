// crates/ferrite-obsv/src/lib.rs
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use once_cell::sync::OnceCell;

static PROM_HANDLE: OnceCell<PrometheusHandle> = OnceCell::new();

/// Call once at startup.
pub fn init_metrics() {
    // get_or_init ensures thread-safe one-time init
    PROM_HANDLE.get_or_init(|| {
        // In 0.17+, new() -> Result<PrometheusBuilder, BuildError>
        let builder = PrometheusBuilder::new(); // or handle the error

        // Optional: set custom buckets here; also returns Result in 0.17+
        // let builder = builder
        //     .set_buckets(&[0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1])
        //     .expect("set buckets");

        builder
            .install_recorder()
            .expect("install prometheus recorder")
    });
}

/// Render text for /metrics
pub fn render_prometheus() -> String {
    PROM_HANDLE
        .get()
        .expect("init_metrics() not called")
        .render()
}

// Re-export macros for convenience in other crates:
pub use metrics::{counter, gauge, histogram};

/// Small RAII timer to record histogram seconds on drop.
pub struct HistoTimer {
    start: std::time::Instant,
    name: &'static str,
}
impl HistoTimer {
    #[inline]
    pub fn start(name: &'static str) -> Self {
        Self {
            start: std::time::Instant::now(),
            name,
        }
    }
}
impl Drop for HistoTimer {
    #[inline]
    fn drop(&mut self) {
        histogram!(self.name).record(self.start.elapsed().as_secs_f64());
    }
}
