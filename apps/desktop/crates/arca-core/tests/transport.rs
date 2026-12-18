use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use arca_core::transport::{
    HeaderMap, HttpClient, HttpError, HttpRequest, HttpResponse, InProcessTransport, Method,
    MethodPolicy, ReqwestTransport, StatusCode, Url,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

#[tokio::test]
async fn policy_checks_methods_and_exact_urls_before_dispatch() {
    let calls = Arc::new(AtomicUsize::new(0));
    let transport = InProcessTransport::new({
        let calls = calls.clone();
        move |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(HttpResponse {
                status: StatusCode::OK,
                headers: HeaderMap::new(),
                body: Vec::new(),
            })
        }
    });
    let endpoint = Url::parse("https://example.test/api/device").unwrap();
    let transport = HttpClient::new(
        transport,
        MethodPolicy::read_only().allow(Method::POST, endpoint.clone()),
    );
    for method in [Method::GET, Method::HEAD, Method::POST] {
        assert!(
            transport
                .send(HttpRequest::new(method, endpoint.clone()))
                .await
                .is_ok()
        );
    }
    for (method, url) in [
        (Method::PUT, endpoint.clone()),
        (
            Method::POST,
            Url::parse("https://other.example.test/api/device").unwrap(),
        ),
        (
            Method::POST,
            Url::parse("https://example.test/api/device?test=1").unwrap(),
        ),
        (
            Method::POST,
            Url::parse("https://example.test/api/other").unwrap(),
        ),
    ] {
        let expected = HttpError::MethodNotAllowed {
            method: method.to_string(),
        };
        assert!(
            matches!(transport.send(HttpRequest::new(method, url)).await, Err(err) if err == expected)
        );
    }
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn reqwest_never_sends_an_unlisted_post_or_follows_a_redirect() {
    let server = MockServer::start().await;
    let origin = Url::parse(&server.uri()).unwrap();
    let endpoint = origin.join("device").unwrap();
    let forbidden = origin.join("forbidden").unwrap();
    Mock::given(method("POST"))
        .and(path("/device"))
        .respond_with(ResponseTemplate::new(307).insert_header("location", forbidden.as_str()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/forbidden"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let transport = HttpClient::new(
        ReqwestTransport::new().unwrap(),
        MethodPolicy::read_only().allow(Method::POST, endpoint.clone()),
    );
    assert!(matches!(
        transport
            .send(HttpRequest::new(Method::POST, forbidden))
            .await,
        Err(HttpError::MethodNotAllowed { .. })
    ));
    let redirect = transport
        .send(HttpRequest::new(Method::POST, endpoint))
        .await
        .unwrap();
    assert_eq!(redirect.status, StatusCode::TEMPORARY_REDIRECT);
    server.verify().await;
}

#[tokio::test]
async fn response_limit_is_enforced_for_success_and_error_bodies() {
    let server = MockServer::start().await;
    for (path_name, status) in [("/success", 200), ("/error", 503)] {
        Mock::given(path(path_name))
            .respond_with(ResponseTemplate::new(status).set_body_bytes(vec![0; 9]))
            .expect(1)
            .mount(&server)
            .await;
    }
    let http = HttpClient::new(ReqwestTransport::new().unwrap(), MethodPolicy::read_only());
    for path_name in ["/success", "/error"] {
        let mut request = HttpRequest::new(
            Method::GET,
            Url::parse(&format!("{}{path_name}", server.uri())).unwrap(),
        );
        request.response_body_limit = 8;
        assert!(matches!(
            http.send(request).await,
            Err(HttpError::ResponseTooLarge)
        ));
    }
    server.verify().await;
}

#[tokio::test]
async fn response_limit_stops_reading_before_chunked_body_finishes() {
    use std::time::Duration;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::oneshot,
    };

    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let (release, released) = oneshot::channel();
    let server = tokio::spawn(async move {
        tokio::time::timeout(Duration::from_secs(5), async {
            let (mut connection, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(connection.read_u8().await.unwrap());
            }
            connection.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n5\r\nworld\r\n").await.unwrap();
            // There is no Content-Length or terminating chunk. Cap before waiting for EOF.
            released.await.unwrap();
        }).await.unwrap();
    });
    let http = HttpClient::new(ReqwestTransport::new().unwrap(), MethodPolicy::read_only());
    let mut request =
        HttpRequest::new(Method::GET, Url::parse(&format!("http://{addr}/")).unwrap());
    request.response_body_limit = 8;
    let result = tokio::time::timeout(Duration::from_secs(4), http.send(request)).await;
    release.send(()).unwrap();
    server.await.unwrap();
    assert!(matches!(result, Ok(Err(HttpError::ResponseTooLarge))));
}

#[tokio::test]
async fn with_timeout_enforces_the_deadline_as_a_typed_timeout() {
    use std::time::{Duration, Instant};

    use arca_core::transport::HttpTransport;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(2)))
        .mount(&server)
        .await;
    let transport = ReqwestTransport::with_timeout(Duration::from_millis(100)).unwrap();
    let request = HttpRequest::new(
        Method::GET,
        Url::parse(&format!("{}/clip", server.uri())).unwrap(),
    );
    let started = Instant::now();
    assert!(matches!(
        transport.send(request).await,
        Err(HttpError::Timeout)
    ));
    assert!(started.elapsed() < Duration::from_millis(500));
}

#[tokio::test]
async fn with_timeout_passes_fast_responses_through() {
    use std::time::Duration;

    use arca_core::transport::HttpTransport;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let transport = ReqwestTransport::with_timeout(Duration::from_millis(100)).unwrap();
    let request = HttpRequest::new(
        Method::GET,
        Url::parse(&format!("{}/clip", server.uri())).unwrap(),
    );
    assert!(transport.send(request).await.is_ok());
}
