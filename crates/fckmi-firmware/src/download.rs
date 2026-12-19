use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use thiserror::Error;
use tokio::{
    fs,
    io::{AsyncSeekExt, AsyncWriteExt},
};

#[derive(Clone, Copy)]
struct DownloadRuntimeOptions {
    allow_loopback_http_for_test: bool,
}

struct DownloadLimits {
    expected_size: Option<u64>,
    max_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadReport {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub checksum_verified: bool,
}

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("Only HTTPS firmware URLs are allowed")]
    InsecureUrl,
    #[error("Invalid firmware URL: {0}")]
    InvalidUrl(String),
    #[error("HTTP request failed: {0}")]
    Request(#[from] reqwest::Error),
    #[error("Firmware server returned HTTP {0}")]
    HttpStatus(reqwest::StatusCode),
    #[error("Server returned an invalid byte range")]
    InvalidRange,
    #[error("Firmware package exceeds the configured size limit")]
    TooLarge,
    #[error("Firmware package size does not match catalog metadata")]
    SizeMismatch,
    #[error("Firmware package SHA-256 does not match the trusted catalog value")]
    ChecksumMismatch,
    #[error("Invalid SHA-256 value")]
    InvalidChecksum,
    #[error("Invalid destination path")]
    InvalidDestination,
    #[error("Destination file already exists")]
    DestinationExists,
    #[error("Firmware download was cancelled; the partial file can be resumed later")]
    Cancelled,
    #[error("File operation failed: {0}")]
    Io(#[from] std::io::Error),
}

fn is_https_or_test_loopback(url: &reqwest::Url, allow_loopback_http_for_test: bool) -> bool {
    if url.scheme() == "https" {
        return true;
    }
    cfg!(test)
        && allow_loopback_http_for_test
        && url.scheme() == "http"
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
}

/// Downloads to a persistent `.part` file and resumes with HTTP Range when supported.
/// The destination is replaced only after all size and digest checks pass.
pub async fn download_resumable(
    url: &str,
    destination: impl AsRef<Path>,
    expected_sha256: Option<&str>,
    expected_size: Option<u64>,
    max_bytes: u64,
) -> Result<DownloadReport, DownloadError> {
    download_resumable_with_progress(
        url,
        destination,
        expected_sha256,
        expected_size,
        max_bytes,
        |_, _| {},
    )
    .await
}

pub async fn download_resumable_with_progress<F>(
    url: &str,
    destination: impl AsRef<Path>,
    expected_sha256: Option<&str>,
    expected_size: Option<u64>,
    max_bytes: u64,
    progress: F,
) -> Result<DownloadReport, DownloadError>
where
    F: Fn(u64, Option<u64>) + Send + Sync,
{
    download_resumable_with_progress_and_cancel(
        url,
        destination,
        expected_sha256,
        expected_size,
        max_bytes,
        progress,
        || false,
    )
    .await
}

pub async fn download_resumable_with_progress_and_cancel<F, C>(
    url: &str,
    destination: impl AsRef<Path>,
    expected_sha256: Option<&str>,
    expected_size: Option<u64>,
    max_bytes: u64,
    progress: F,
    should_cancel: C,
) -> Result<DownloadReport, DownloadError>
where
    F: Fn(u64, Option<u64>) + Send + Sync,
    C: Fn() -> bool + Send + Sync,
{
    download_resumable_with_progress_and_cancel_inner(
        url,
        destination,
        expected_sha256,
        DownloadLimits {
            expected_size,
            max_bytes,
        },
        progress,
        should_cancel,
        DownloadRuntimeOptions {
            allow_loopback_http_for_test: false,
        },
    )
    .await
}

async fn download_resumable_with_progress_and_cancel_inner<F, C>(
    url: &str,
    destination: impl AsRef<Path>,
    expected_sha256: Option<&str>,
    limits: DownloadLimits,
    progress: F,
    should_cancel: C,
    runtime: DownloadRuntimeOptions,
) -> Result<DownloadReport, DownloadError>
where
    F: Fn(u64, Option<u64>) + Send + Sync,
    C: Fn() -> bool + Send + Sync,
{
    if should_cancel() {
        return Err(DownloadError::Cancelled);
    }
    let url =
        reqwest::Url::parse(url).map_err(|error| DownloadError::InvalidUrl(error.to_string()))?;
    if !is_https_or_test_loopback(&url, runtime.allow_loopback_http_for_test) {
        return Err(DownloadError::InsecureUrl);
    }
    if limits.max_bytes == 0 {
        return Err(DownloadError::TooLarge);
    }
    if let Some(hash) = expected_sha256 {
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(DownloadError::InvalidChecksum);
        }
    }

    crate::tls::ensure_rustls_provider();

    let destination = destination.as_ref();
    let parent = destination
        .parent()
        .ok_or(DownloadError::InvalidDestination)?;
    let name = destination
        .file_name()
        .ok_or(DownloadError::InvalidDestination)?
        .to_string_lossy();
    if name.is_empty() {
        return Err(DownloadError::InvalidDestination);
    }
    if fs::try_exists(destination).await? {
        return Err(DownloadError::DestinationExists);
    }
    fs::create_dir_all(parent).await?;
    let partial = destination.with_file_name(format!("{name}.part"));
    let existing_size = match fs::metadata(&partial).await {
        Ok(metadata) if metadata.is_file() => metadata.len(),
        Ok(_) => return Err(DownloadError::InvalidDestination),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error.into()),
    };
    if existing_size > limits.max_bytes {
        return Err(DownloadError::TooLarge);
    }

    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()?;
    let mut request = client.get(url);
    if existing_size > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={existing_size}-"));
    }
    let send = request.send();
    tokio::pin!(send);
    let mut response = loop {
        tokio::select! {
            response = &mut send => break response?,
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                if should_cancel() {
                    return Err(DownloadError::Cancelled);
                }
            }
        }
    };
    if !is_https_or_test_loopback(response.url(), runtime.allow_loopback_http_for_test) {
        return Err(DownloadError::InsecureUrl);
    }

    let mut append = existing_size > 0;
    if append {
        if response.status() == reqwest::StatusCode::PARTIAL_CONTENT {
            let range = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .ok_or(DownloadError::InvalidRange)?;
            if !range.starts_with(&format!("bytes {existing_size}-")) {
                return Err(DownloadError::InvalidRange);
            }
        } else if response.status().is_success() {
            append = false;
        } else {
            return Err(DownloadError::HttpStatus(response.status()));
        }
    } else if response.status() != reqwest::StatusCode::OK {
        return Err(DownloadError::HttpStatus(response.status()));
    }

    let response_size = response.content_length().unwrap_or(0);
    let base_size = if append { existing_size } else { 0 };
    if base_size.saturating_add(response_size) > limits.max_bytes {
        return Err(DownloadError::TooLarge);
    }

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&partial)
        .await?;
    if append {
        file.seek(std::io::SeekFrom::End(0)).await?;
    } else {
        file.set_len(0).await?;
    }

    let mut received = 0_u64;
    let declared_total = (response_size > 0).then_some(base_size.saturating_add(response_size));
    progress(base_size, declared_total);
    loop {
        if should_cancel() {
            return Err(DownloadError::Cancelled);
        }
        let chunk = tokio::select! {
            chunk = response.chunk() => chunk?,
            _ = tokio::time::sleep(Duration::from_millis(200)) => continue,
        };
        let Some(chunk) = chunk else { break };
        received = received
            .checked_add(chunk.len() as u64)
            .ok_or(DownloadError::TooLarge)?;
        if base_size.saturating_add(received) > limits.max_bytes {
            return Err(DownloadError::TooLarge);
        }
        file.write_all(&chunk).await?;
        progress(base_size.saturating_add(received), declared_total);
    }
    file.sync_all().await?;
    drop(file);

    if response_size > 0 && received != response_size {
        return Err(DownloadError::SizeMismatch);
    }
    let total_bytes = base_size.saturating_add(received);
    if limits.expected_size.is_some_and(|size| size != total_bytes) {
        return Err(DownloadError::SizeMismatch);
    }
    let digest = fckmi_security::sha256_file(&partial)?;
    if expected_sha256.is_some_and(|expected| !digest.eq_ignore_ascii_case(expected)) {
        fs::remove_file(&partial).await?;
        return Err(DownloadError::ChecksumMismatch);
    }
    fs::rename(&partial, destination).await?;

    Ok(DownloadReport {
        path: destination.to_path_buf(),
        bytes: total_bytes,
        sha256: digest,
        checksum_verified: expected_sha256.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        },
        thread,
    };

    #[tokio::test]
    async fn cancellation_before_start_does_not_touch_destination_or_network() {
        let destination = std::env::temp_dir().join(format!(
            "fckmi-download-cancel-{}.zip",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let result = download_resumable_with_progress_and_cancel(
            "https://example.invalid/rom.zip",
            &destination,
            None,
            None,
            1024,
            |_, _| {},
            || true,
        )
        .await;
        assert!(matches!(result, Err(DownloadError::Cancelled)));
        assert!(!destination.exists());
    }

    #[tokio::test]
    async fn interrupted_stream_resumes_partial_file_and_verifies_final_digest() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut first, _) = listener.accept().unwrap();
            let mut first_request = BufReader::new(first.try_clone().unwrap());
            let mut line = String::new();
            let _ = first_request.read_line(&mut line);
            loop {
                line.clear();
                if first_request.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            first
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nabcd",
                )
                .unwrap();
            first.flush().unwrap();
            thread::sleep(Duration::from_millis(500));
            let _ = first.write_all(b"efghij");
            let _ = first.flush();

            let (mut resumed, _) = listener.accept().unwrap();
            let mut request = BufReader::new(resumed.try_clone().unwrap());
            let mut line = String::new();
            let _ = request.read_line(&mut line);
            let mut range = None;
            loop {
                line.clear();
                if request.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if line.to_ascii_lowercase().starts_with("range:") {
                    range = Some(line.trim().to_owned());
                }
            }
            assert_eq!(range.as_deref(), Some("range: bytes=4-"));
            resumed
                .write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-9/10\r\nContent-Length: 6\r\nConnection: close\r\n\r\nefghij")
                .unwrap();
            resumed.flush().unwrap();
        });

        let destination = std::env::temp_dir().join(format!(
            "fckmi-download-resume-{}.zip",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cancelled = Arc::new(AtomicBool::new(false));
        let progress_cancelled = cancelled.clone();
        let first = download_resumable_with_progress_and_cancel_inner(
            &format!("http://{address}/firmware.zip"),
            &destination,
            Some("72399361da6a7754fec986dca5b7cbaf1c810a28ded4abaf56b2106d06cb78b0"),
            DownloadLimits {
                expected_size: Some(10),
                max_bytes: 1024,
            },
            move |bytes, _| {
                if bytes >= 4 {
                    progress_cancelled.store(true, Ordering::Relaxed);
                }
            },
            {
                let cancelled = cancelled.clone();
                move || cancelled.load(Ordering::Relaxed)
            },
            DownloadRuntimeOptions {
                allow_loopback_http_for_test: true,
            },
        )
        .await;
        assert!(matches!(first, Err(DownloadError::Cancelled)));
        assert!(!destination.exists());
        assert_eq!(
            fs::read(destination.with_file_name(format!(
                "{}.part",
                destination.file_name().unwrap().to_string_lossy()
            )))
            .await
            .unwrap(),
            b"abcd"
        );

        let resumed = download_resumable_with_progress_and_cancel_inner(
            &format!("http://{address}/firmware.zip"),
            &destination,
            Some("72399361da6a7754fec986dca5b7cbaf1c810a28ded4abaf56b2106d06cb78b0"),
            DownloadLimits {
                expected_size: Some(10),
                max_bytes: 1024,
            },
            |_, _| {},
            || false,
            DownloadRuntimeOptions {
                allow_loopback_http_for_test: true,
            },
        )
        .await
        .unwrap();
        server.join().unwrap();
        assert_eq!(resumed.bytes, 10);
        assert!(resumed.checksum_verified);
        assert_eq!(fs::read(&destination).await.unwrap(), b"abcdefghij");
        fs::remove_file(destination).await.unwrap();
    }
}
