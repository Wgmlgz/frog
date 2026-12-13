use reqwest::{redirect::Policy, Client, Url};
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{
    http::{header, Method, Request, Response, StatusCode},
    AppHandle, Manager,
};
use uuid::Uuid;

const TTL: Duration = Duration::from_secs(15 * 60);
const MAX_TICKETS: usize = 8192;
const MAX_PLAYLIST: usize = 2 * 1024 * 1024;
const MAX_MEDIA: usize = 24 * 1024 * 1024;
// Android's custom-protocol handler waits at most 30 seconds for the response.
const SNAPSHOT_BUDGET: Duration = Duration::from_secs(25);

#[derive(Clone)]
struct Source {
    url: Url,
    expires: Instant,
    image: bool,
}

#[derive(Default)]
pub(crate) struct Media {
    tickets: Mutex<VecDeque<(Uuid, Source)>>,
    client: OnceLock<Client>,
    snapshot_client: OnceLock<Client>,
}

impl Media {
    pub(crate) fn clear(&self) {
        if let Ok(mut tickets) = self.tickets.lock() {
            tickets.clear();
        }
    }

    fn issue(&self, source: Source) -> Option<String> {
        let mut tickets = self.tickets.lock().ok()?;
        let now = Instant::now();
        if source.expires <= now {
            return None;
        }
        tickets.retain(|(_, ticket)| ticket.expires > now);
        if let Some((id, _)) = tickets.iter().find(|(_, ticket)| {
            ticket.url == source.url
                && ticket.image == source.image
                && ticket.expires == source.expires
        }) {
            return Some(id.to_string());
        }
        if tickets.len() >= MAX_TICKETS {
            tickets.pop_front();
        }
        let id = Uuid::new_v4();
        tickets.push_back((id, source));
        Some(id.to_string())
    }

    fn get(&self, name: &str) -> Option<Source> {
        let id = Uuid::parse_str(name).ok()?;
        let tickets = self.tickets.lock().ok()?;
        let now = Instant::now();
        tickets
            .iter()
            .find(|(ticket, source)| *ticket == id && source.expires > now)
            .map(|(_, source)| source.clone())
    }

    pub(crate) fn snapshot(&self, url: &str) -> Option<String> {
        self.issue(Source {
            url: validate(Url::parse(url).ok()?)?,
            expires: Instant::now() + TTL,
            image: true,
        })
    }

    pub(crate) fn stream(&self, url: &str) -> Option<String> {
        let mut url = validate(Url::parse(url).ok()?)?;
        if !url.path().ends_with(".m3u8") {
            let path = format!("{}/index.m3u8", url.path().trim_end_matches('/'));
            url.set_path(&path);
        }
        self.issue(Source {
            url,
            expires: Instant::now() + TTL,
            image: false,
        })
    }

    fn client(&self) -> Result<&Client, String> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }
        let client = super::gate::client()?;
        let _ = self.client.set(client);
        self.client
            .get()
            .ok_or_else(|| "Could not initialize the Intelpark media connection".into())
    }

    fn snapshot_client(&self) -> Result<&Client, reqwest::Error> {
        if let Some(client) = self.snapshot_client.get() {
            return Ok(client);
        }
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .referer(false)
            .redirect(Policy::custom(|attempt| {
                if validate(attempt.url().clone()).is_some() {
                    Policy::default().redirect(attempt)
                } else {
                    attempt.error("Unsupported Intelpark snapshot redirect")
                }
            }))
            .build()?;
        Ok(self.snapshot_client.get_or_init(|| client))
    }

    fn child(&self, parent: &Source, uri: &str) -> Option<String> {
        let mut url = validate(parent.url.join(uri).ok()?)?;
        if url.host_str() == parent.url.host_str()
            && !url.query_pairs().any(|(key, _)| key == "token")
        {
            for (_, token) in parent.url.query_pairs().filter(|(key, _)| key == "token") {
                url.query_pairs_mut().append_pair("token", &token);
            }
        }
        self.issue(Source {
            url,
            expires: parent.expires,
            image: false,
        })
    }

    fn playlist(&self, source: &Source, data: &[u8]) -> Option<Vec<u8>> {
        let data = std::str::from_utf8(data).ok()?;
        if !data.starts_with("#EXTM3U") {
            return None;
        }
        let mut result = String::new();
        for line in data.lines().map(str::trim) {
            if line.starts_with("#EXT") {
                let mut rest = line;
                while let Some((before, after)) = rest.split_once("URI=\"") {
                    let (uri, tail) = after.split_once('"')?;
                    result.push_str(before);
                    result.push_str("URI=\"");
                    result.push_str(&self.child(source, uri)?);
                    result.push('"');
                    rest = tail;
                }
                result.push_str(rest);
            } else if line.is_empty() || line.starts_with('#') {
                result.push_str(line);
            } else {
                result.push_str(&self.child(source, line)?);
            }
            result.push('\n');
        }
        Some(result.into_bytes())
    }
}

fn validate(url: Url) -> Option<Url> {
    let host = url.host_str()?;
    (url.scheme() == "https"
        && (host == "intelpark.ru" || host.ends_with(".intelpark.ru"))
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

fn response(status: StatusCode, mime: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Range")
        .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, OPTIONS")
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "Content-Range, Accept-Ranges",
        )
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .expect("static media response headers")
}

async fn fetch_snapshot(client: &Client, url: &Url) -> Option<Response<Vec<u8>>> {
    let mut retried = false;
    let upstream = loop {
        match client
            .get(url.clone())
            .header(header::ACCEPT_ENCODING, "identity")
            .send()
            .await
        {
            Ok(upstream) => break upstream,
            Err(error) if !retried && (error.is_connect() || error.is_request()) => {
                retried = true;
            }
            Err(_) => return None,
        }
    };
    let status = upstream.status();
    if status != StatusCode::OK && status != StatusCode::PARTIAL_CONTENT {
        return None;
    }
    let mime = match media_type(upstream.headers()) {
        "image/jpeg" => "image/jpeg",
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        _ => return None,
    };
    let data = super::gate::collect(upstream, MAX_MEDIA).await.ok()?;
    Some(response(status, mime, data))
}

fn media_type(headers: &header::HeaderMap) -> &str {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .unwrap_or_default()
}

pub(crate) async fn serve(app: &AppHandle, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let media = app.state::<Media>();
    let error = |status| response(status, "text/plain", Vec::new());
    if request.method() == Method::OPTIONS {
        return error(StatusCode::NO_CONTENT);
    }
    if request.method() != Method::GET {
        return error(StatusCode::METHOD_NOT_ALLOWED);
    }
    let Some(source) = media.get(request.uri().path().trim_start_matches('/')) else {
        return error(StatusCode::NOT_FOUND);
    };
    if source.image {
        let Ok(client) = media.snapshot_client() else {
            return error(StatusCode::BAD_GATEWAY);
        };
        return tokio::time::timeout(SNAPSHOT_BUDGET, fetch_snapshot(client, &source.url))
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| error(StatusCode::BAD_GATEWAY));
    }
    let Ok(client) = media.client() else {
        return error(StatusCode::BAD_GATEWAY);
    };
    let is_playlist = source.url.path().ends_with(".m3u8");
    let mut fetch = client
        .get(source.url.clone())
        .header(header::ACCEPT_ENCODING, "identity");
    if !is_playlist {
        if let Some(range) = request.headers().get(header::RANGE) {
            fetch = fetch.header(header::RANGE, range);
        }
    }
    let Ok(upstream) = fetch.send().await else {
        return error(StatusCode::BAD_GATEWAY);
    };
    let status = upstream.status();
    if status != StatusCode::OK && status != StatusCode::PARTIAL_CONTENT {
        return error(StatusCode::BAD_GATEWAY);
    }
    let headers = upstream.headers().clone();
    let mime = media_type(&headers);
    let playlist = is_playlist
        || matches!(
            mime,
            "application/vnd.apple.mpegurl" | "application/x-mpegurl"
        );
    let Ok(data) =
        super::gate::collect(upstream, if playlist { MAX_PLAYLIST } else { MAX_MEDIA }).await
    else {
        return error(StatusCode::BAD_GATEWAY);
    };
    if playlist {
        return match media.playlist(&source, &data) {
            Some(data) => response(StatusCode::OK, "application/vnd.apple.mpegurl", data),
            None => error(StatusCode::BAD_GATEWAY),
        };
    }
    let content_type = match mime {
        "image/jpeg" | "image/png" | "image/webp" | "video/mp4" | "video/mp2t" | "audio/aac"
        | "text/vtt" => mime,
        _ if source.url.path().ends_with(".ts") => "video/mp2t",
        _ if source.url.path().ends_with(".m4s") => "video/iso.segment",
        _ if source.url.path().ends_with(".mp4") => "video/mp4",
        _ => "application/octet-stream",
    };
    let mut output = response(status, content_type, data);
    for name in [header::CONTENT_RANGE, header::ACCEPT_RANGES] {
        if let Some(value) = headers.get(&name) {
            output.headers_mut().insert(name, value.clone());
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn snapshot_retries_a_connection_closed_before_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!(
            "http://{}/snapshot",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let server = thread::spawn(move || {
            for reply in [
                &b""[..],
                &b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: 4\r\nConnection: close\r\n\r\n\xff\xd8\xff\xd9"[..],
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&socket);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
                    line.clear();
                }
                socket.write_all(reply).unwrap();
            }
        });

        let client = Client::builder().no_proxy().build().unwrap();
        let result = tauri::async_runtime::block_on(fetch_snapshot(&client, &url)).unwrap();
        assert_eq!(result.status(), StatusCode::OK);
        assert_eq!(result.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(result.body().as_slice(), b"\xff\xd8\xff\xd9");
        server.join().unwrap();
    }

    #[test]
    fn playlist_routes_segments_and_keys_without_exposing_the_token() {
        let media = Media::default();
        let ticket = media
            .stream("https://video.intelpark.ru/live/gate?token=fixture")
            .unwrap();
        let root = media.get(&ticket).unwrap();
        assert_eq!(root.url.path(), "/live/gate/index.m3u8");

        let input = b"#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:4,\nsegment.ts\n";
        let output = String::from_utf8(media.playlist(&root, input).unwrap()).unwrap();
        assert!(!output.contains("fixture"));
        let lines: Vec<_> = output.lines().collect();
        let key = lines[1].split('"').nth(1).unwrap();
        for (ticket, path) in [
            (key, "/live/gate/key.bin"),
            (lines[3], "/live/gate/segment.ts"),
        ] {
            let resource = media.get(ticket).unwrap();
            assert_eq!(resource.url.path(), path);
            assert_eq!(resource.url.query(), Some("token=fixture"));
        }
        assert!(media
            .playlist(&root, b"#EXTM3U\nhttps://example.org/segment.ts\n")
            .is_none());
    }
}
