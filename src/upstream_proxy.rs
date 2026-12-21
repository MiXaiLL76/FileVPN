use std::io;

use http::{Method, Request, Uri, header};
use http_body_util::Empty;
use hyper::body::Bytes;
use hyper::client::conn::http1;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::proxy::matcher::{Intercept, Matcher};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tower_service::Service;

use crate::routing::Destination;

pub(crate) trait DestinationStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> DestinationStream for T {}

pub(crate) fn intercept(matcher: &Matcher, target: &Destination) -> io::Result<Option<Intercept>> {
    let port = match target {
        Destination::Ip(address) => address.port(),
        Destination::Name(_, port) => *port,
    };
    let scheme = if port == 443 { "https" } else { "http" };
    let uri = Uri::builder()
        .scheme(scheme)
        .authority(target.to_string())
        .path_and_query("/")
        .build()
        .map_err(io::Error::other)?;
    Ok(matcher.intercept(&uri))
}

pub(crate) async fn connect(
    proxy: &Intercept,
    authority: String,
) -> io::Result<Box<dyn DestinationStream>> {
    let uri = proxy.uri().clone();
    let mut request = Request::builder()
        .method(Method::CONNECT)
        .uri(&authority)
        .header(header::HOST, &authority);
    if let Some(auth) = proxy.basic_auth() {
        request = request.header(header::PROXY_AUTHORIZATION, auth.clone());
    }
    let request = request
        .body(Empty::<Bytes>::new())
        .map_err(io::Error::other)?;

    match uri.scheme_str() {
        Some("http") => {
            let stream = HttpConnector::new()
                .call(uri)
                .await
                .map_err(io::Error::other)?;
            open(stream, request).await
        }
        Some("https") => {
            let mut connector = hyper_rustls::HttpsConnectorBuilder::new()
                .with_provider_and_native_roots(rustls::crypto::aws_lc_rs::default_provider())?
                .https_only()
                .enable_http1()
                .build();
            let stream = connector.call(uri).await.map_err(io::Error::other)?;
            open(stream, request).await
        }
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "upstream proxy must use http or https",
        )),
    }
}

async fn open(
    stream: impl hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
    request: Request<Empty<Bytes>>,
) -> io::Result<Box<dyn DestinationStream>> {
    let (mut sender, connection) = http1::handshake(stream).await.map_err(io::Error::other)?;
    let upgrade = async {
        let response = sender
            .send_request(request)
            .await
            .map_err(io::Error::other)?;
        if !response.status().is_success() {
            return Err(io::Error::other(format!(
                "upstream proxy returned {}",
                response.status()
            )));
        }
        hyper::upgrade::on(response).await.map_err(io::Error::other)
    };
    tokio::pin!(upgrade);
    let connection = connection.with_upgrades();
    tokio::pin!(connection);
    let stream = tokio::select! {
        result = &mut upgrade => result?,
        result = &mut connection => {
            result.map_err(io::Error::other)?;
            upgrade.await?
        }
    };
    Ok(Box::new(TokioIo::new(stream)))
}
