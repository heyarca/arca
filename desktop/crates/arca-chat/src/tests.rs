//! Crate tests: SQLite CRUD and title rules, key sources, the timestamped
//! system prompt, and both streaming model clients against a local mock SSE
//! server on 127.0.0.1. No real API is contacted.

use std::io::Write;

use arca_core::secrets::{MemorySecretStore, SecretStore};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::client::{ChatClient, Provider};
use crate::key::{ApiKey, KeyError, from_secret_file, from_store};
use crate::prompt;
use crate::store::{ChatRole, ChatStore, thread_title};
use crate::{ChatError, MAX_OUTPUT_TOKENS, SYSTEM_PROMPT, Turn};

fn key() -> ApiKey {
    ApiKey::parse("sk-ant-test-key-0123456789abcdef").unwrap()
}

/// SSE response body chunks as raw bytes (a split can land inside a character).
fn sse(chunks: &[&str]) -> Vec<Vec<u8>> {
    chunks
        .iter()
        .map(|chunk| chunk.as_bytes().to_vec())
        .collect()
}

fn turns(values: &[(&str, &str)]) -> Vec<Turn> {
    values
        .iter()
        .map(|(role, text)| Turn {
            role: if *role == "user" {
                ChatRole::User
            } else {
                ChatRole::Assistant
            },
            text: (*text).to_owned(),
        })
        .collect()
}

// MARK: Store

#[test]
fn threads_round_trip_with_messages_and_titles() {
    let store = ChatStore::open_in_memory().unwrap();
    let thread = store.create_thread("").unwrap();

    let listed = store.list_threads().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, thread.id);
    assert_eq!(listed[0].title, "");
    assert!(listed[0].messages.is_empty());

    let first = store
        .append_message(&thread.id, ChatRole::User, "안녕 오늘 일정 정리해 줘")
        .unwrap();
    assert_eq!(first.role, ChatRole::User);
    store
        .append_message(&thread.id, ChatRole::Assistant, "오늘 일정은 두 가지예요.")
        .unwrap();

    let read = store.read_thread(&thread.id).unwrap().unwrap();
    assert_eq!(read.messages.len(), 2);
    assert_eq!(read.messages[0].markdown, "안녕 오늘 일정 정리해 줘");
    assert_eq!(read.messages[1].role, ChatRole::Assistant);
    assert_eq!(read.title, "안녕 오늘 일정 정리해 줘");
    assert!(read.updated_at >= read.created_at);

    // A later user message never renames the thread.
    store
        .append_message(&thread.id, ChatRole::User, "다른 질문이 있어요")
        .unwrap();
    assert_eq!(
        store.read_thread(&thread.id).unwrap().unwrap().title,
        "안녕 오늘 일정 정리해 줘"
    );

    let listed = store.list_threads().unwrap();
    assert_eq!(listed[0].messages.len(), 3);
}

#[test]
fn the_newest_thread_lists_first_and_delete_cascades_messages() {
    let store = ChatStore::open_in_memory().unwrap();
    let older = store.create_thread("older").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    store.create_thread("newer").unwrap();
    store
        .append_message(&older.id, ChatRole::User, "touch the older thread")
        .unwrap();

    let listed = store.list_threads().unwrap();
    assert_eq!(
        listed.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
        vec!["older", "newer"]
    );

    assert!(store.delete_thread(&older.id).unwrap());
    assert!(store.read_thread(&older.id).unwrap().is_none());
    assert!(!store.delete_thread(&older.id).unwrap());
    assert_eq!(store.list_threads().unwrap().len(), 1);
}

#[test]
fn appending_to_a_missing_thread_reports_not_found() {
    let store = ChatStore::open_in_memory().unwrap();
    let error = store
        .append_message("missing", ChatRole::User, "hello")
        .unwrap_err();
    assert_eq!(error, ChatError::NotFound);
    assert!(store.read_thread("missing").unwrap().is_none());
}

#[test]
fn reopening_the_database_keeps_every_thread() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("chat.db");
    {
        let store = ChatStore::open(&path).unwrap();
        let thread = store.create_thread("").unwrap();
        store
            .append_message(&thread.id, ChatRole::User, "reopen me")
            .unwrap();
    }
    let store = ChatStore::open(&path).unwrap();
    let threads = store.list_threads().unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].title, "reopen me");
    assert_eq!(threads[0].messages.len(), 1);
}

#[test]
fn thread_titles_cut_the_first_line_on_char_boundaries() {
    assert_eq!(thread_title("  첫 줄\n둘째 줄  "), "첫 줄");
    assert_eq!(thread_title("\n\n   \n"), "");
    let long = "가".repeat(80);
    let cut = thread_title(&long);
    assert_eq!(cut.chars().count(), crate::TITLE_MAX_CHARS);
    assert!(long.starts_with(&cut));
}

// MARK: Keys

#[test]
fn reads_a_provisioned_0600_key_file() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("key");
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut file = std::fs::File::create(&path).unwrap();
            writeln!(file, "  sk-ant-live-key-9876543210abcdef  ").unwrap();
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .unwrap();
        }
        #[cfg(not(unix))]
        {
            let mut file = std::fs::File::create(&path).unwrap();
            writeln!(file, "  sk-ant-live-key-9876543210abcdef  ").unwrap();
        }
    }
    let key = from_secret_file(&path).unwrap().unwrap();
    assert_eq!(key.expose(), "sk-ant-live-key-9876543210abcdef");
    assert_eq!(format!("{key:?}"), "ApiKey([redacted])");
}

#[cfg(unix)]
#[test]
fn refuses_wide_permissions_symlinks_and_short_values() {
    let directory = TempDir::new().unwrap();
    let wide = directory.path().join("wide");
    std::fs::write(&wide, "sk-ant-key-0123456789abcdef").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&wide, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(from_secret_file(&wide), Err(KeyError::Source));

    let target = directory.path().join("target");
    std::fs::write(&target, "sk-ant-key-0123456789abcdef").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
    let link = directory.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(from_secret_file(&link), Err(KeyError::Source));

    let short = directory.path().join("short");
    std::fs::write(&short, "tiny").unwrap();
    std::fs::set_permissions(&short, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(from_secret_file(&short), Err(KeyError::Source));
}

#[test]
fn a_missing_key_file_is_not_an_error() {
    let directory = TempDir::new().unwrap();
    assert_eq!(from_secret_file(&directory.path().join("absent")), Ok(None));
}

#[test]
fn keychain_entries_round_trip_like_files() {
    let store = MemorySecretStore::default();
    assert_eq!(from_store(&store, "chat.anthropic"), Ok(None));
    store
        .set("chat.anthropic", "sk-ant-key-0123456789abcdef")
        .unwrap();
    assert_eq!(
        from_store(&store, "chat.anthropic")
            .unwrap()
            .unwrap()
            .expose(),
        "sk-ant-key-0123456789abcdef"
    );
    store.set("chat.anthropic", "short").unwrap();
    assert_eq!(from_store(&store, "chat.anthropic"), Err(KeyError::Source));
}

// MARK: Prompt

#[test]
fn the_system_prompt_is_the_arca_voice_with_a_date_block() {
    let stamped = prompt::system_prompt().unwrap();
    assert!(stamped.starts_with(SYSTEM_PROMPT));
    assert!(SYSTEM_PROMPT.contains("[BROWSER: <one sentence describing what to do>]"));
    assert!(stamped.contains("Right now it is"));
    assert!(stamped.contains("in the user's time zone (UTC"));
}

// MARK: Mock SSE server

/// One recorded request.
struct Recorded {
    path: String,
    authorization: Option<String>,
    x_api_key: Option<String>,
    anthropic_version: Option<String>,
    body: serde_json::Value,
}

/// Serves exactly one HTTP/1.1 response with a chunked body built from `chunks`
/// (each written and flushed as its own chunk), then records the request. The
/// returned handle resolves once the request has been received; await it after
/// the client work.
async fn serve_sse(
    chunks: Vec<Vec<u8>>,
    status: u16,
) -> (tokio::task::JoinHandle<Recorded>, url::Url) {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let address = listener.local_addr().unwrap();
    let endpoint = url::Url::parse(&format!("http://{address}/v1/test")).unwrap();
    let recorded = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket, &chunks, status).await
    });
    (recorded, endpoint)
}

/// Reads the request head, then responds immediately — the mock never waits
/// for the full request body, because a streaming client may not finish
/// writing it before the reply arrives (and may drop the connection early on
/// an error path). Writes on the error paths ignore broken pipes.
async fn read_request(socket: &mut TcpStream, chunks: &[Vec<u8>], status: u16) -> Recorded {
    let (path, headers, body_read) = read_head(socket).await;
    // The client may drop the response early on an error path; ignore the
    // resulting broken pipe instead of failing the test harness.
    let reason = if status == 200 { "OK" } else { "Denied" };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
    );
    let _ = socket.write_all(head.as_bytes()).await;
    for chunk in chunks {
        write_chunk(socket, chunk).await;
    }
    write_chunk(socket, b"").await;
    let _ = socket.flush().await;
    let _ = socket.shutdown().await;
    let content_length: usize = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .map(|(_, value)| value.parse().unwrap())
        .unwrap_or(0);
    let body = drain_body(socket, body_read, content_length).await;
    let header = |name: &str| {
        headers
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.clone())
    };
    Recorded {
        path,
        authorization: header("authorization"),
        x_api_key: header("x-api-key"),
        anthropic_version: header("anthropic-version"),
        body: serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null),
    }
}

async fn write_chunk(socket: &mut TcpStream, bytes: &[u8]) {
    let _ = socket
        .write_all(format!("{:x}\r\n", bytes.len()).as_bytes())
        .await;
    let _ = socket.write_all(bytes).await;
    let _ = socket.write_all(b"\r\n").await;
    let _ = socket.flush().await;
}

/// The request head plus however many body bytes arrived with it.
async fn read_head(socket: &mut TcpStream) -> (String, Vec<(String, String)>, Vec<u8>) {
    let mut raw = Vec::new();
    let mut buffer = [0u8; 1024];
    while !raw.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = socket.read(&mut buffer).await.unwrap();
        assert!(read > 0, "connection closed before the request finished");
        raw.extend_from_slice(&buffer[..read]);
    }
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap();
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap();
    let path = request_line.split(' ').nth(1).unwrap().to_owned();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    (path, headers, raw[split + 4..].to_vec())
}

/// Finishes the body read when the client is still writing it. A client that
/// dropped the connection ends the drain at EOF; the partial body is fine for
/// error-path tests, which assert no body fields.
async fn drain_body(socket: &mut TcpStream, mut body: Vec<u8>, content_length: usize) -> Vec<u8> {
    let mut buffer = [0u8; 4096];
    while body.len() < content_length {
        let read = socket.read(&mut buffer).await.unwrap_or(0);
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buffer[..read]);
    }
    body
}

// MARK: Anthropic client

#[tokio::test]
async fn anthropic_streams_deltas_and_replays_the_history() {
    let chunks = sse(&[
        "event: message_start\ndata: {\"type\":\"message_start\"}\n\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"첫\"}}\n\n",
        "data: {\"type\":\"ping\"}\n\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\" 번째 문장\"}}\n\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    ]);
    let (server, endpoint) = serve_sse(chunks, 200).await;
    let client = ChatClient::new(
        Provider::Anthropic,
        endpoint,
        "claude-sonnet-5".into(),
        key(),
    )
    .unwrap();
    let history = turns(&[
        ("user", "안녕"),
        ("assistant", "무엇을 도와줄까요?"),
        ("user", "오늘 일정 정리해 줘"),
    ]);
    let mut deltas = Vec::new();
    let reply = client
        .stream_reply(&history, |delta| deltas.push(delta.to_owned()))
        .await
        .unwrap();
    assert_eq!(deltas, vec!["첫", " 번째 문장"]);
    assert_eq!(reply, "첫 번째 문장");
    let request = server.await.unwrap();
    assert_eq!(request.path, "/v1/test");
    assert_eq!(request.x_api_key.as_deref(), Some(key().expose()));
    assert_eq!(request.anthropic_version.as_deref(), Some("2023-06-01"));
    assert_eq!(
        request.authorization.as_deref(),
        Some(format!("Bearer {}", key().expose()).as_str())
    );
    assert_eq!(request.body["model"], "claude-sonnet-5");
    assert_eq!(request.body["max_tokens"], MAX_OUTPUT_TOKENS);
    assert_eq!(request.body["stream"], serde_json::json!(true));
    assert!(
        request.body["system"]
            .as_str()
            .unwrap()
            .starts_with("You are ARCA")
    );
    let messages = request.body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"][0]["type"], "text");
    assert_eq!(messages[0]["content"][0]["text"], "안녕");
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[2]["content"][0]["text"], "오늘 일정 정리해 줘");
}

#[tokio::test]
async fn anthropic_api_errors_report_the_status() {
    let (server, endpoint) = serve_sse(sse(&["data: {\"error\":{}}\n\n"]), 401).await;
    let client = ChatClient::new(
        Provider::Anthropic,
        endpoint,
        "claude-sonnet-5".into(),
        key(),
    )
    .unwrap();
    let error = client
        .stream_reply(&turns(&[("user", "hi")]), |_| {})
        .await
        .unwrap_err();
    assert_eq!(error, ChatError::Api { status: 401 });
    let request = server.await.unwrap();
    assert_eq!(request.path, "/v1/test");
}

#[tokio::test]
async fn anthropic_error_events_and_empty_streams_fail() {
    let (server, endpoint) = serve_sse(
        sse(&["data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\"}}\n\n"]),
        200,
    )
    .await;
    let client = ChatClient::new(
        Provider::Anthropic,
        endpoint,
        "claude-sonnet-5".into(),
        key(),
    )
    .unwrap();
    assert_eq!(
        client.stream_reply(&turns(&[("user", "hi")]), |_| {}).await,
        Err(ChatError::Provider)
    );
    assert_eq!(server.await.unwrap().path, "/v1/test");

    let (server, endpoint) = serve_sse(sse(&["data: {\"type\":\"ping\"}\n\n"]), 200).await;
    let client = ChatClient::new(
        Provider::Anthropic,
        endpoint,
        "claude-sonnet-5".into(),
        key(),
    )
    .unwrap();
    assert_eq!(
        client.stream_reply(&turns(&[("user", "hi")]), |_| {}).await,
        Err(ChatError::InvalidResponse)
    );
    assert_eq!(server.await.unwrap().path, "/v1/test");
}

// MARK: OpenAI client

#[tokio::test]
async fn openai_streams_deltas_and_types_content_by_role() {
    let chunks = sse(&[
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Here\"}\n\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\" is the plan.\"}\n\n",
        ": keep-alive comment\n\n",
        "data: {\"type\":\"response.completed\"}\n\n",
    ]);
    let (server, endpoint) = serve_sse(chunks, 200).await;
    let client = ChatClient::new(Provider::OpenAI, endpoint, "gpt-4o-mini".into(), key()).unwrap();
    let history = turns(&[
        ("user", "Plan the release"),
        ("assistant", "Draft ready"),
        ("user", "Shorten it"),
    ]);
    let mut deltas = Vec::new();
    let reply = client
        .stream_reply(&history, |delta| deltas.push(delta.to_owned()))
        .await
        .unwrap();
    assert_eq!(deltas, vec!["Here", " is the plan."]);
    assert_eq!(reply, "Here is the plan.");
    let request = server.await.unwrap();
    assert_eq!(request.path, "/v1/test");
    assert_eq!(request.x_api_key, None);
    assert_eq!(request.anthropic_version, None);
    assert_eq!(
        request.authorization.as_deref(),
        Some(format!("Bearer {}", key().expose()).as_str())
    );
    assert_eq!(request.body["model"], "gpt-4o-mini");
    assert_eq!(request.body["max_output_tokens"], MAX_OUTPUT_TOKENS);
    assert_eq!(request.body["stream"], serde_json::json!(true));
    assert!(
        request.body["instructions"]
            .as_str()
            .unwrap()
            .starts_with("You are ARCA")
    );
    let input = request.body["input"].as_array().unwrap();
    assert_eq!(input.len(), 3);
    assert_eq!(input[0]["content"][0]["type"], "input_text");
    assert_eq!(input[0]["content"][0]["text"], "Plan the release");
    assert_eq!(input[1]["role"], "assistant");
    assert_eq!(input[1]["content"][0]["type"], "output_text");
    assert_eq!(input[1]["content"][0]["text"], "Draft ready");
}

#[tokio::test]
async fn openai_failures_map_to_provider_and_status() {
    let (server, endpoint) = serve_sse(
        sse(&["data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"message\":\"overloaded\"}}}\n\n"]),
        200,
    )
    .await;
    let client = ChatClient::new(Provider::OpenAI, endpoint, "gpt-4o-mini".into(), key()).unwrap();
    assert_eq!(
        client.stream_reply(&turns(&[("user", "hi")]), |_| {}).await,
        Err(ChatError::Provider)
    );
    assert_eq!(server.await.unwrap().path, "/v1/test");

    let (server, endpoint) = serve_sse(sse(&["data: {}"]), 429).await;
    let client = ChatClient::new(Provider::OpenAI, endpoint, "gpt-4o-mini".into(), key()).unwrap();
    assert_eq!(
        client.stream_reply(&turns(&[("user", "hi")]), |_| {}).await,
        Err(ChatError::Api { status: 429 })
    );
    let _ = server.await;
}

/// A multibyte character split across body chunks must survive reassembly.
#[tokio::test]
async fn sse_reassembly_keeps_split_multibyte_characters() {
    let event = "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"안녕하세요\"}}\n\n";
    // Nine bytes from the end cuts the last syllable mid-character.
    let cut = event.len() - 9;
    assert!(!event.is_char_boundary(cut));
    let bytes = event.as_bytes();
    let (server, endpoint) =
        serve_sse(vec![bytes[..cut].to_vec(), bytes[cut..].to_vec()], 200).await;
    let client = ChatClient::new(
        Provider::Anthropic,
        endpoint,
        "claude-sonnet-5".into(),
        key(),
    )
    .unwrap();
    let mut deltas = Vec::new();
    let reply = client
        .stream_reply(&turns(&[("user", "hi")]), |delta| {
            deltas.push(delta.to_owned())
        })
        .await
        .unwrap();
    assert_eq!(deltas, vec!["안녕하세요"]);
    assert_eq!(reply, "안녕하세요");
    let request = server.await.unwrap();
    assert_eq!(request.path, "/v1/test");
}
