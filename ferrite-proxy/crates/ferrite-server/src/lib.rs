use bytes::Bytes;
use ferrite_obsv::{HistoTimer, render_prometheus};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as AutoBuilder;
use metrics::counter;
use std::{convert::Infallible, net::SocketAddr};
use tokio::net::TcpListener;
use tracing::{error, info};

pub struct HttpServer {
    addr: SocketAddr,
}

impl HttpServer {
    pub fn new(addr: SocketAddr) -> Self {
        Self { addr }
    }

    pub async fn run(self) -> anyhow::Result<()> {
        let listener = TcpListener::bind(self.addr).await?;
        info!(addr=%self.addr, "http server listening");

        let builder = AutoBuilder::new(TokioExecutor::new()); // clonable

        loop {
            let (io, peer) = listener.accept().await?;
            let svc = service_fn(handle);
            let io = TokioIo::new(io);

            // clone the builder for this task
            let b = builder.clone();

            tokio::spawn(async move {
                if let Err(err) = b.serve_connection(io, svc).await {
                    error!(%err, %peer, "connection error");
                }
            });
        }
    }
}

fn route(method: &Method, path: &str) -> (StatusCode, Bytes) {
    match (method, path) {
        (&Method::GET, "/hello") => (StatusCode::OK, Bytes::from_static(b"Hello, world!\n")),
        (&Method::GET, "/metrics") => (StatusCode::OK, Bytes::from(render_prometheus())), // String -> Bytes
        _ => (StatusCode::NOT_FOUND, Bytes::from_static(b"not found\n")),
    }
}

async fn handle(req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    counter!("ferrite_requests_total").increment(1);
    let _t = HistoTimer::start("ferrite_request_duration_seconds");
    info!("request received: {}", req.uri().path());
    let (status, body) = route(req.method(), req.uri().path());
    info!("response sent: {}", status);
    let mut res = Response::new(Full::new(body));
    *res.status_mut() = status;
    res.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        hyper::header::HeaderValue::from_static("text/plain; version=0.0.4"),
    );
    if res.status().is_server_error() {
        counter!("ferrite_request_errors_total").increment(1);
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_hello_ok() {
        let (status, body) = route(&Method::GET, "/hello");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, Bytes::from_static(b"Hello, world!\n"));
    }

    #[test]
    fn route_404() {
        let (status, _) = route(&Method::GET, "/nope");
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
