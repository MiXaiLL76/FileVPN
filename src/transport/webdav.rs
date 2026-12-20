use std::io;
use std::time::Duration;

use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, Url, header};
use roxmltree::Document;

use super::remote::http_error;
use crate::protocol::MAX_FRAME_LEN;

const LIST_LIMIT: usize = 1024 * 1024;
const DAV: &str = "DAV:";

pub(super) struct WebDav {
    client: Client,
    root: Url,
    credentials: Option<(String, String)>,
}

impl WebDav {
    pub(super) async fn new(
        endpoint: &str,
        prefix: &str,
        credentials: Option<(String, String)>,
    ) -> io::Result<Self> {
        let https_endpoint;
        let endpoint = if let Some(address) = endpoint.strip_prefix("davs://") {
            https_endpoint = format!("https://{address}");
            &https_endpoint
        } else {
            endpoint
        };
        let endpoint = super::remote::endpoint_url(endpoint)?;
        if credentials.is_some() && endpoint.scheme() != "https" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "WebDAV credentials require HTTPS",
            ));
        }

        let client = Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(request_error)?;
        let mut transport = Self {
            client,
            root: endpoint,
            credentials,
        };
        transport.root = transport.url(&format!("{prefix}/"))?;
        super::remote::wait_ready(false, || transport.ensure_collection("")).await?;
        Ok(transport)
    }

    fn url(&self, key: &str) -> io::Result<Url> {
        self.root.join(key).map_err(io::Error::other)
    }

    fn request(&self, method: Method, key: &str) -> io::Result<RequestBuilder> {
        let request = self
            .client
            .request(method, self.url(key)?)
            .header(header::CACHE_CONTROL, "no-cache");
        Ok(match &self.credentials {
            Some((user, password)) => request.basic_auth(user, Some(password)),
            None => request,
        })
    }

    pub(super) async fn ensure_collection(&self, key: &str) -> io::Result<()> {
        let response = self
            .request(dav_method(b"MKCOL"), key)?
            .send()
            .await
            .map_err(request_error)?;
        match response.status() {
            StatusCode::CREATED => Ok(()),
            StatusCode::METHOD_NOT_ALLOWED => {
                let response = self.propfind(key, "0").await?;
                let xml = bounded_body(response, LIST_LIMIT).await?;
                let document = parse_xml(&xml)?;
                if document
                    .descendants()
                    .any(|node| node.has_tag_name((DAV, "collection")))
                {
                    Ok(())
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "WebDAV path is not a collection",
                    ))
                }
            }
            status => Err(http_error("WebDAV MKCOL", status.as_u16())),
        }
    }

    async fn propfind(&self, key: &str, depth: &str) -> io::Result<Response> {
        let response = self
            .request(dav_method(b"PROPFIND"), key)?
            .header("Depth", depth)
            .header(header::CONTENT_TYPE, "application/xml")
            .body("<D:propfind xmlns:D=\"DAV:\"><D:prop><D:resourcetype/></D:prop></D:propfind>")
            .send()
            .await
            .map_err(request_error)?;
        if response.status() != StatusCode::MULTI_STATUS {
            return Err(http_error("WebDAV PROPFIND", response.status().as_u16()));
        }
        Ok(response)
    }

    pub(super) async fn ready_keys(&self) -> io::Result<Vec<String>> {
        let response = self.propfind("", "1").await?;
        let body = bounded_body(response, LIST_LIMIT).await?;
        let document = parse_xml(&body)?;
        if !document.root_element().has_tag_name((DAV, "multistatus")) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected WebDAV multistatus XML",
            ));
        }
        let mut keys = Vec::new();
        for entry in document
            .root_element()
            .children()
            .filter(|node| node.has_tag_name((DAV, "response")))
        {
            let Some(href) = entry
                .children()
                .find(|node| node.has_tag_name((DAV, "href")))
                .and_then(|node| node.text())
            else {
                continue;
            };
            let Ok(url) = self.root.join(href) else {
                continue;
            };
            if url.origin() != self.root.origin() {
                continue;
            }
            if let Some(key) = url.path().strip_prefix(self.root.path())
                && super::remote::ready_session(key).is_some()
            {
                keys.push(key.to_owned());
            }
        }
        Ok(keys)
    }

    pub(super) async fn put(&self, key: &str, bytes: Vec<u8>) -> io::Result<()> {
        let response = self
            .request(Method::PUT, key)?
            .header(header::IF_NONE_MATCH, "*")
            .body(bytes)
            .send()
            .await
            .map_err(request_error)?;
        match response.status() {
            StatusCode::CREATED | StatusCode::NO_CONTENT | StatusCode::OK => Ok(()),
            status => Err(http_error("WebDAV PUT", status.as_u16())),
        }
    }

    pub(super) async fn get(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        let response = self
            .request(Method::GET, key)?
            .send()
            .await
            .map_err(request_error)?;
        match response.status() {
            StatusCode::OK => bounded_body(response, MAX_FRAME_LEN).await.map(Some),
            StatusCode::NOT_FOUND => Ok(None),
            status => Err(http_error("WebDAV GET", status.as_u16())),
        }
    }

    pub(super) async fn exists(&self, key: &str) -> io::Result<bool> {
        let response = self
            .request(Method::HEAD, key)?
            .send()
            .await
            .map_err(request_error)?;
        match response.status() {
            StatusCode::OK => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            status => Err(http_error("WebDAV HEAD", status.as_u16())),
        }
    }

    pub(super) async fn delete(&self, key: &str) -> io::Result<()> {
        let response = self
            .request(Method::DELETE, key)?
            .send()
            .await
            .map_err(request_error)?;
        match response.status() {
            StatusCode::NO_CONTENT | StatusCode::OK | StatusCode::NOT_FOUND => Ok(()),
            status => Err(http_error("WebDAV DELETE", status.as_u16())),
        }
    }
}

fn dav_method(name: &[u8]) -> Method {
    Method::from_bytes(name).expect("static WebDAV method")
}

fn request_error(error: reqwest::Error) -> io::Error {
    let kind = if error.is_timeout() {
        io::ErrorKind::TimedOut
    } else if error.is_connect() {
        io::ErrorKind::ConnectionAborted
    } else {
        io::ErrorKind::Other
    };
    io::Error::new(kind, error.without_url())
}

fn parse_xml(body: &[u8]) -> io::Result<Document<'_>> {
    let text = std::str::from_utf8(body).map_err(io::Error::other)?;
    Document::parse(text).map_err(io::Error::other)
}

async fn bounded_body(mut response: Response, limit: usize) -> io::Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "WebDAV response exceeds its size limit",
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        if chunk.len() > limit - body.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "WebDAV response exceeds its size limit",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
