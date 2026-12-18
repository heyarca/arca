use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) struct Multipart {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// Builds the `multipart/form-data` body exactly as the route parses it
/// (`boundedFormData`, route.ts:113): scalar fields first, then the
/// `file` part with its content type, mirroring the Swift client's encoder.
pub(crate) fn build(fields: &[(&str, String)], filename: &str, file_bytes: &[u8]) -> Multipart {
    let boundary = format!("arca-transcribe-{}", boundary_suffix());
    let mut bytes = Vec::with_capacity(file_bytes.len() + 512);
    for (name, value) in fields {
        bytes.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        bytes.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        bytes.extend_from_slice(value.as_bytes());
        bytes.extend_from_slice(b"\r\n");
    }
    bytes.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    bytes.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n")
            .as_bytes(),
    );
    bytes.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    bytes.extend_from_slice(file_bytes);
    bytes.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Multipart {
        content_type: format!("multipart/form-data; boundary={boundary}"),
        bytes,
    }
}

fn boundary_suffix() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_matches_the_swift_field_and_file_layout() {
        let body = build(&[("engine", "scribe".to_owned())], "clip-3.wav", &[1, 2, 3]);
        let text = String::from_utf8(body.bytes.clone()).unwrap();
        assert!(
            body.content_type
                .starts_with("multipart/form-data; boundary=arca-transcribe-")
        );
        let boundary = body.content_type.rsplit('=').next().unwrap();
        assert_eq!(
            text,
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"engine\"\r\n\r\nscribe\r\n\
                 --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"clip-3.wav\"\r\n\
                 Content-Type: audio/wav\r\n\r\n\u{1}\u{2}\u{3}\r\n--{boundary}--\r\n"
            )
        );
    }
}
