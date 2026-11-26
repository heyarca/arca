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
