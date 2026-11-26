use std::sync::{Arc, Mutex};

use arca_core::arca::DeviceCredential;
use arca_core::transport::{
    HeaderMap, HttpClient, HttpRequest, HttpResponse, InProcessTransport, Method, MethodPolicy,
    StatusCode, Url,
};

#[tokio::test]
async fn authorize_sets_only_the_sensitive_device_header() {
    let token = "d1.device01.c2VjcmV0";
    let credential = DeviceCredential::parse(token.to_owned()).unwrap();
    let captured = Arc::new(Mutex::new(None::<(Vec<u8>, bool)>));
    let transport = InProcessTransport::new({
        let captured = Arc::clone(&captured);
        move |request| {
            let proof = request.headers.get("x-arca-device");
            *captured.lock().unwrap() =
                proof.map(|value| (value.as_bytes().to_vec(), value.is_sensitive()));
            Ok(HttpResponse {
                status: StatusCode::OK,
                headers: HeaderMap::new(),
                body: Vec::new(),
            })
        }
    });
    let http = HttpClient::new(transport, MethodPolicy::read_only());
    let request = credential.authorize(HttpRequest::new(
        Method::GET,
        Url::parse("https://example.test/api/arca/me").unwrap(),
    ));
    assert_eq!(request.headers.len(), 1);
    http.send(request).await.unwrap();
    let proof = captured
        .lock()
        .unwrap()
        .clone()
        .expect("Transport captured the proof header");
    assert_eq!(proof.0, token.as_bytes());
    assert!(proof.1);
}

#[test]
fn debug_output_never_contains_the_device_token() {
    let token = "d1.device01.c2VjcmV0";
    let credential = DeviceCredential::parse(token.to_owned()).unwrap();
    let request = credential.authorize(HttpRequest::new(
        Method::GET,
        Url::parse("https://example.test/api/arca/me").unwrap(),
    ));
    let debug = format!("{credential:?} {request:?}");
    assert!(!debug.contains(token));
    assert!(!debug.contains("c2VjcmV0"));
    assert!(debug.contains("DeviceCredential([redacted])"));
}
