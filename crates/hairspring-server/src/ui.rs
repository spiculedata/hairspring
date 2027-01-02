use axum::body::Body;
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::Response;
use rust_embed::{EmbeddedFile, RustEmbed};
use std::borrow::Cow;

#[derive(RustEmbed)]
#[folder = "../../web/dist/"]
struct Assets;

const FALLBACK_HTML: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Hairspring</title>\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"></head><body style=\"font-family:system-ui;max-width:42rem;margin:3rem auto;padding:0 1rem\">\
<h1>Hairspring</h1><p>The server is running, but the web UI has not been built into this binary.</p>\
<p>Build it with <code>make ui</code> and rebuild, or use the REST API under <code>/api</code> and the MCP endpoint at <code>/mcp</code>.</p></body></html>";

/// Content types for the file kinds a built single-page app contains.
fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn clean(path: &str) -> Option<String> {
    let p = path.trim_start_matches('/');
    if p.contains("..") || p.contains('\\') || p.contains('\0') {
        return None;
    }
    Some(p.to_string())
}

/// The build puts a hash of the contents into the name of every file here, so a name always has the same bytes.
const HASHED_DIR: &str = "assets/";
/// The build writes a compressed copy of each text file beside it, under this ending (`web/vite.config.ts`).
const GZIP_ENDING: &str = ".gz";
const KEEP_FOR_A_YEAR: &str = "public, max-age=31536000, immutable";
const ASK_EACH_TIME: &str = "no-cache";

/// Whether the client takes gzip: named with a weight above 0, or not named and `*` has one.
fn takes_gzip(headers: &HeaderMap) -> bool {
    let weight = |name: &str| {
        headers
            .get_all(header::ACCEPT_ENCODING)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .find_map(|part| {
                let mut words = part.split(';').map(str::trim);
                let is_named = words.next()?.eq_ignore_ascii_case(name);
                let q = words.find_map(|w| w.strip_prefix("q=").or_else(|| w.strip_prefix("Q=")));
                is_named.then(|| q.map_or(1.0, |q| q.parse::<f32>().unwrap_or(0.0)))
            })
    };
    weight("gzip").or_else(|| weight("*")).unwrap_or(0.0) > 0.0
}

/// A tag that changes with the contents. It is weak: the compressed copy and the file itself are the same page.
fn tag_of(sha256: &[u8; 32]) -> String {
    let hash: String = sha256[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("W/\"{hash}\"")
}

fn has_it(headers: &HeaderMap, tag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|t| matches!(t.trim(), "*") || t.trim() == tag)
}

fn page(mime: &str, cache: &'static str) -> axum::http::response::Builder {
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, cache)
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; style-src 'self' 'unsafe-inline'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
        )
        .header(header::X_FRAME_OPTIONS, "DENY")
}

fn serve(name: &str, file: EmbeddedFile, headers: &HeaderMap) -> Response {
    let tag = tag_of(&file.metadata.sha256_hash());
    respond(name, file.data, &tag, headers)
}

/// One file of the UI, compressed when there is such a copy and the client takes it, or 304 when the client has it.
fn respond(name: &str, data: Cow<'static, [u8]>, tag: &str, headers: &HeaderMap) -> Response {
    let cache = match name.starts_with(HASHED_DIR) {
        true => KEEP_FOR_A_YEAR,
        false => ASK_EACH_TIME,
    };
    let answer = page(mime_for(name), cache)
        .header(header::ETAG, tag)
        .header(header::VARY, "Accept-Encoding");
    if has_it(headers, tag) {
        return answer
            .status(StatusCode::NOT_MODIFIED)
            .body(Body::empty())
            .unwrap_or_default();
    }
    let compressed = takes_gzip(headers)
        .then(|| Assets::get(&format!("{name}{GZIP_ENDING}")))
        .flatten();
    match compressed {
        Some(copy) => answer
            .header(header::CONTENT_ENCODING, "gzip")
            .body(Body::from(copy.data.into_owned())),
        None => answer.body(Body::from(data.into_owned())),
    }
    .unwrap_or_default()
}

/// Serves embedded assets; unknown paths fall back to the single-page app shell.
pub async fn handler(uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") || path == "/api" || path.starts_with("/mcp") {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{\"error\":\"not found\"}"))
            .unwrap_or_default();
    }
    if let Some(rel) = clean(path).filter(|p| !p.is_empty()) {
        if let Some(file) = Assets::get(&rel) {
            return serve(&rel, file, &headers);
        }
    }
    match Assets::get("index.html") {
        Some(index) => serve("index.html", index, &headers),
        None => page("text/html; charset=utf-8", ASK_EACH_TIME)
            .body(Body::from(FALLBACK_HTML))
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn with(name: header::HeaderName, value: &str) -> HeaderMap {
        HeaderMap::from_iter([(name, HeaderValue::from_str(value).unwrap())])
    }

    /// A file that the build does not have, so that no compressed copy of it can be there.
    fn sent(name: &str, headers: &HeaderMap) -> Response {
        respond(
            name,
            Cow::Borrowed(b"let a = 1;"),
            &tag_of(&[7; 32]),
            headers,
        )
    }

    #[test]
    fn gzip_is_sent_only_to_a_client_that_takes_it() {
        for (value, takes) in [
            ("gzip, deflate, br, zstd", true),
            ("br;q=1.0, GZIP;q=0.5", true),
            ("*", true),
            ("gzip;q=0, *", false),
            ("gzip;q=0.000", false),
            ("identity", false),
            ("gzip;q=x", false),
            ("xgzip", false),
        ] {
            let headers = with(header::ACCEPT_ENCODING, value);
            assert_eq!(takes_gzip(&headers), takes, "{value}");
        }
        assert!(!takes_gzip(&HeaderMap::new()));
    }

    #[test]
    fn a_file_named_by_its_contents_is_kept_for_a_year_and_any_other_is_asked_for_each_time() {
        let cache = |name: &str| {
            let r = sent(name, &HeaderMap::new());
            r.headers()[header::CACHE_CONTROL]
                .to_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(cache("assets/index-BqVkXc3Z.js"), KEEP_FOR_A_YEAR);
        for name in ["index.html", "theme-init.js", "favicon.svg"] {
            assert_eq!(cache(name), ASK_EACH_TIME, "{name}");
        }
    }

    #[test]
    fn a_client_that_has_the_file_gets_no_second_copy() {
        let first = sent("none.html", &HeaderMap::new());
        assert_eq!(first.status(), StatusCode::OK);
        let tag = first.headers()[header::ETAG].to_str().unwrap();
        let again = sent(
            "none.html",
            &with(header::IF_NONE_MATCH, &format!("\"other\", {tag}")),
        );
        assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(again.headers()[header::ETAG], *tag);
        let other = sent("none.html", &with(header::IF_NONE_MATCH, "W/\"0\""));
        assert_eq!(other.status(), StatusCode::OK);
        assert_eq!(other.headers()[header::VARY], "Accept-Encoding");
    }
}
