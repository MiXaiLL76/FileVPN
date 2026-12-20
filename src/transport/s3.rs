use std::io;
use std::time::Duration;

use aws_config::{BehaviorVersion, Region, retry::RetryConfig, timeout::TimeoutConfig};
use aws_sdk_s3::{
    Client,
    config::{Credentials, RequestChecksumCalculation},
    error::SdkError,
    primitives::ByteStream,
};
use tokio::io::AsyncReadExt;

use super::remote::http_error;
use crate::protocol::MAX_FRAME_LEN;

pub(super) struct S3 {
    client: Client,
    bucket: String,
    prefix: String,
}

impl S3 {
    pub(super) async fn new(
        bucket: String,
        prefix: String,
        endpoint: Option<&str>,
        region: Option<String>,
        path_style: bool,
        credentials: Option<Credentials>,
    ) -> io::Result<Self> {
        let mut config = aws_config::defaults(BehaviorVersion::latest())
            .retry_config(RetryConfig::standard().with_max_attempts(1))
            .timeout_config(
                TimeoutConfig::builder()
                    .connect_timeout(Duration::from_secs(3))
                    .operation_timeout(Duration::from_secs(8))
                    .build(),
            );
        if let Some(region) = region {
            config = config.region(Region::new(region));
        }
        if let Some(credentials) = credentials {
            config = config.credentials_provider(credentials);
        }
        let shared = config.load().await;
        if shared.region().is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "S3 requires a region",
            ));
        }
        let mut config = aws_sdk_s3::config::Builder::from(&shared)
            .force_path_style(path_style)
            .request_checksum_calculation(RequestChecksumCalculation::WhenRequired);
        if let Some(endpoint) = endpoint {
            super::remote::endpoint_url(endpoint)?;
            config = config.endpoint_url(endpoint);
        }
        Ok(Self {
            client: Client::from_conf(config.build()),
            bucket,
            prefix: format!("{prefix}/"),
        })
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    pub(super) async fn list(&self, search: &str) -> io::Result<Vec<String>> {
        let prefix = self.key(search);
        let mut pages = self
            .client
            .list_objects_v2()
            .bucket(&self.bucket)
            .prefix(&prefix)
            .max_keys(256)
            .into_paginator()
            .send();
        let mut keys = Vec::new();
        while let Some(page) = pages.next().await {
            let page = page.map_err(|error| sdk_error("S3 LIST", error))?;
            keys.extend(page.contents().iter().filter_map(|obj| {
                let key = obj.key()?;
                key.strip_prefix(&prefix)?;
                key.strip_prefix(&self.prefix).map(str::to_owned)
            }));
            if keys.len() > 4096 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "S3 listing exceeds 4096 entries",
                ));
            }
        }
        Ok(keys)
    }

    pub(super) async fn put(&self, key: &str, bytes: Vec<u8>) -> io::Result<()> {
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(self.key(key))
            .if_none_match("*")
            .body(ByteStream::from(bytes))
            .send()
            .await
            .map(|_| ())
            .map_err(|error| sdk_error("S3 PUT", error))
    }

    pub(super) async fn get(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        let result = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(self.key(key))
            .send()
            .await;
        let output = match result {
            Ok(output) => output,
            Err(error) if status(&error) == Some(404) => return Ok(None),
            Err(error) => return Err(sdk_error("S3 GET", error)),
        };
        let mut body = Vec::new();
        let mut reader = output
            .body
            .into_async_read()
            .take((MAX_FRAME_LEN + 1) as u64);
        tokio::time::timeout(Duration::from_secs(8), reader.read_to_end(&mut body)).await??;
        if body.len() > MAX_FRAME_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "S3 object exceeds frame size",
            ));
        }
        Ok(Some(body))
    }

    pub(super) async fn exists(&self, key: &str) -> io::Result<bool> {
        match self
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(self.key(key))
            .send()
            .await
        {
            Ok(_) => Ok(true),
            Err(error) if status(&error) == Some(404) => Ok(false),
            Err(error) => Err(sdk_error("S3 HEAD", error)),
        }
    }

    pub(super) async fn delete(&self, key: &str) -> io::Result<()> {
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(self.key(key))
            .send()
            .await
            .map(|_| ())
            .map_err(|error| sdk_error("S3 DELETE", error))
    }
}

fn status<E>(error: &SdkError<E>) -> Option<u16> {
    error
        .raw_response()
        .map(|response| response.status().as_u16())
}

fn sdk_error<E: std::error::Error + Send + Sync + 'static>(
    operation: &str,
    error: SdkError<E>,
) -> io::Error {
    if let Some(status) = status(&error) {
        return http_error(operation, status);
    }
    let kind = match error {
        SdkError::TimeoutError(_) => io::ErrorKind::TimedOut,
        SdkError::DispatchFailure(_) => io::ErrorKind::ConnectionAborted,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, format!("{operation}: {error}"))
}
