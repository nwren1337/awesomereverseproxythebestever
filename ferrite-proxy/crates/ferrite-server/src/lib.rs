use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as AutoBuilder;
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

fn route(method: &Method, path: &str) -> (StatusCode, &'static [u8]) {
    match (method, path) {
        (&Method::GET, "/hello") => (StatusCode::OK, b"Hello, world!\n"),
        _ => (StatusCode::NOT_FOUND, b"not found\n"),
    }
}

async fn handle(req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    info!("request received: {}", req.uri().path());
    let (status, body) = route(req.method(), req.uri().path());
    info!("response sent: {}", status);
    let mut res = Response::new(Full::new(Bytes::from_static(body)));
    *res.status_mut() = status;
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_hello_ok() {
        let (status, body) = route(&Method::GET, "/hello");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, b"Hello, world!\n");
    }

    #[test]
    fn route_404() {
        let (status, _) = route(&Method::GET, "/nope");
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
