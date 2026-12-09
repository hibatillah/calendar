//! Profile photos: where they may come from, what size is asked for and what is accepted.

use super::*;
use crate::{
    ImageFormat, MAX_AVATAR_BYTES, MAX_AVATAR_PIXELS, auth::profile_granted,
    avatar::is_google_image_url, sized_avatar_url, test_png,
};

fn png() -> Vec<u8> {
    test_png(128, 128)
}

fn gif(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend([0, 0, 0]);

    bytes
}

fn jpeg(width: u16, height: u16) -> Vec<u8> {
    // SOI, a JFIF application segment to step over, then the baseline frame header.
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    bytes.extend([0; 14]);
    bytes.extend([0xFF, 0xC0, 0x00, 0x11, 8]);
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);

    bytes
}

fn webp_riff(chunk: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
    bytes.extend(chunk);
    bytes.extend((body.len() as u32).to_le_bytes());
    bytes.extend(body);

    bytes
}

fn webp_lossy(width: u16, height: u16) -> Vec<u8> {
    let mut body = vec![0, 0, 0, 0x9D, 0x01, 0x2A];
    body.extend(width.to_le_bytes());
    body.extend(height.to_le_bytes());

    webp_riff(b"VP8 ", &body)
}

fn webp_lossless(width: u32, height: u32) -> Vec<u8> {
    let mut body = vec![0x2F];
    body.extend(((width - 1) | ((height - 1) << 14)).to_le_bytes());

    webp_riff(b"VP8L", &body)
}

fn webp_extended(width: u32, height: u32) -> Vec<u8> {
    let mut body = vec![0; 4];
    body.extend(&(width - 1).to_le_bytes()[..3]);
    body.extend(&(height - 1).to_le_bytes()[..3]);

    webp_riff(b"VP8X", &body)
}

/// Userinfo names a photo on the fake itself (the client's allowed image origin in tests).
fn picture_server(answer: impl Fn(&Request) -> Reply + Send + 'static) -> Fake {
    serve_replies(move |request| match request.path() {
        "/userinfo" => Reply::Json(
            200,
            json!({"sub": "subject-1", "email": "a@example.com", "picture": format!("http://{}/photo/abc=s96-c", request.header("host").unwrap())}),
        ),
        _ => answer(request),
    })
}

#[test]
fn only_https_google_image_hosts_are_requested() {
    for allowed in [
        "https://lh3.googleusercontent.com/a/abc=s96-c",
        "https://LH3.GoogleUserContent.com/a/abc",
    ] {
        assert!(is_google_image_url(allowed), "{allowed}");
    }
    for refused in [
        "http://lh3.googleusercontent.com/a/abc",
        "https://evilgoogleusercontent.com/a/abc",
        "https://lh3.googleusercontent.com.evil.example/a/abc",
        "https://lh3.googleusercontent.com@evil.example/a/abc",
        "https://evil.example/lh3.googleusercontent.com/a/abc",
        "https://lh3.googleusercontent.com:8443/a/abc",
        "https://googleusercontent.com/a/abc",
        "https://.googleusercontent.com/a/abc",
        "ftp://lh3.googleusercontent.com/a/abc",
        "",
    ] {
        assert!(!is_google_image_url(refused), "{refused}");
    }
}

#[test]
fn the_size_option_is_replaced_or_appended_only_where_the_layout_has_one() {
    let sized = "https://lh3.googleusercontent.com/a/abc=s128-c";

    assert_eq!(
        sized_avatar_url("https://lh3.googleusercontent.com/a/abc=s96-c"),
        sized
    );
    assert_eq!(
        sized_avatar_url("https://lh3.googleusercontent.com/a/abc=w50-h50"),
        sized
    );
    assert_eq!(
        sized_avatar_url("https://lh3.googleusercontent.com/a/abc"),
        sized
    );
    // The older layout names a file; its size is not ours to guess.
    let old = "https://lh3.googleusercontent.com/-x/AAA/AAA/AAA/s96-c/photo.jpg";
    assert_eq!(sized_avatar_url(old), old);
    let with_query = "https://lh3.googleusercontent.com/a/abc?sz=50";
    assert_eq!(sized_avatar_url(with_query), with_query);
}

#[test]
fn magic_bytes_decide_what_counts_as_a_picture() {
    assert_eq!(ImageFormat::sniff(&png()), Some(ImageFormat::Png));
    assert_eq!(
        ImageFormat::sniff(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]),
        Some(ImageFormat::Jpeg)
    );
    assert_eq!(ImageFormat::sniff(b"GIF89a.."), Some(ImageFormat::Gif));
    assert_eq!(
        ImageFormat::sniff(b"RIFF\x10\0\0\0WEBPVP8 "),
        Some(ImageFormat::Webp)
    );
    assert_eq!(ImageFormat::sniff(b"<html>error</html>"), None);
    assert_eq!(ImageFormat::sniff(b"<svg xmlns=\"\"></svg>"), None);
    assert_eq!(ImageFormat::sniff(b""), None);
}

#[test]
fn a_photo_is_downloaded_at_the_wanted_size_without_any_credential() {
    let fake = picture_server(|_| Reply::Image(200, png()));
    let google = google(&fake);

    let image = google
        .download_avatar(&format!("{}/photo/abc=s96-c", fake.origin))
        .unwrap();

    assert_eq!(image.format, ImageFormat::Png);
    assert_eq!(image.bytes, png());
    let request = fake.last();
    assert_eq!(request.path(), "/photo/abc=s128-c");
    assert!(
        request.header("authorization").is_none(),
        "the image host never sees the access token"
    );
}

#[test]
fn a_url_outside_the_image_hosts_is_refused_before_any_request() {
    let fake = picture_server(|_| Reply::Image(200, png()));
    let google = google(&fake);

    // The fake allows only its own origin; a Google host is not that origin in this setup.
    let error = google
        .download_avatar("https://lh3.googleusercontent.com/a/abc")
        .err()
        .unwrap();

    assert_eq!(error, Error::InvalidResponse);
    assert!(fake.requests.lock().unwrap().is_empty());
}

#[test]
fn a_failed_oversized_or_non_image_answer_is_an_error_not_an_empty_picture() {
    let failing = picture_server(|_| Reply::Json(404, json!({})));
    assert_eq!(
        google(&failing)
            .download_avatar(&format!("{}/photo/abc", failing.origin))
            .err(),
        Some(Error::NotFound)
    );

    let page = picture_server(|_| Reply::Image(200, b"<html>sign in</html>".to_vec()));
    assert_eq!(
        google(&page)
            .download_avatar(&format!("{}/photo/abc", page.origin))
            .err(),
        Some(Error::InvalidResponse)
    );

    let huge = picture_server(|_| {
        let mut bytes = png();
        bytes.resize(MAX_AVATAR_BYTES as usize + 1, 0);

        Reply::Image(200, bytes)
    });
    assert_eq!(
        google(&huge)
            .download_avatar(&format!("{}/photo/abc", huge.origin))
            .err(),
        Some(Error::InvalidResponse)
    );

    let redirect = picture_server(|_| Reply::Json(302, json!({})));
    assert!(
        google(&redirect)
            .download_avatar(&format!("{}/photo/abc", redirect.origin))
            .is_err()
    );
}

#[test]
fn the_picture_url_is_read_from_userinfo_with_the_access_token() {
    let fake = picture_server(|_| Reply::Json(404, json!({})));

    let url = google(&fake)
        .fetch_picture_url("access-1", "subject-1")
        .unwrap();

    assert_eq!(url, format!("{}/photo/abc=s96-c", fake.origin));
    assert_eq!(fake.last().header("authorization"), Some("Bearer access-1"));
}

#[test]
fn only_an_answer_without_a_picture_reads_as_none() {
    let fake = serve(|_| (200, json!({"sub": "subject-1"})));

    assert_eq!(
        google(&fake)
            .fetch_picture_url("access-1", "subject-1")
            .unwrap(),
        ""
    );
}

#[test]
fn a_picture_on_another_host_is_an_error_not_no_picture() {
    for picture in ["http://example.com/p.png", "https://example.com/p.png"] {
        let fake = serve(move |_| (200, json!({"sub": "subject-1", "picture": picture})));

        assert_eq!(
            google(&fake)
                .fetch_picture_url("access-1", "subject-1")
                .err(),
            Some(Error::InvalidResponse),
            "{picture}"
        );
    }
}

#[test]
fn an_answer_for_another_account_is_refused() {
    let fake = picture_server(|_| Reply::Json(404, json!({})));

    assert_eq!(
        google(&fake)
            .fetch_picture_url("access-1", "someone-else")
            .err(),
        Some(Error::AccountMismatch)
    );
}

#[test]
fn a_failed_userinfo_call_is_an_error_not_no_picture() {
    let fake = serve(|_| (500, json!({})));

    assert!(
        google(&fake)
            .fetch_picture_url("access-1", "subject-1")
            .is_err()
    );
}

#[test]
fn a_sign_in_only_says_there_is_no_picture_when_the_profile_was_granted() {
    let google = google(&serve(|_| (404, json!({}))));
    let allowed = format!(
        "{}/photo/abc",
        google.endpoints.avatar_origin.clone().unwrap()
    );

    assert_eq!(
        google.reported_picture(&sign_in_scope(), allowed.clone()),
        (allowed.clone(), true)
    );
    assert_eq!(
        google.reported_picture(&sign_in_scope(), String::new()),
        (String::new(), true),
        "profile granted and no picture: really none"
    );
    assert_eq!(
        google.reported_picture("openid email", String::new()),
        (String::new(), false),
        "without the profile scope Google leaves the field out: it says nothing"
    );
    assert_eq!(
        google.reported_picture(&sign_in_scope(), "https://example.com/p.png".into()),
        (String::new(), false),
        "a URL that is not an image host never replaces a good one"
    );
    assert!(profile_granted(
        "openid https://www.googleapis.com/auth/userinfo.profile"
    ));
    assert!(!profile_granted("openid email"));
}

#[test]
fn headers_give_the_pixel_size_of_each_format() {
    assert_eq!(
        ImageFormat::Png.pixel_size(&test_png(96, 64)),
        Some((96, 64))
    );
    assert_eq!(ImageFormat::Gif.pixel_size(&gif(100, 50)), Some((100, 50)));
    assert_eq!(
        ImageFormat::Jpeg.pixel_size(&jpeg(128, 96)),
        Some((128, 96))
    );
    assert_eq!(
        ImageFormat::Webp.pixel_size(&webp_lossy(120, 80)),
        Some((120, 80))
    );
    assert_eq!(
        ImageFormat::Webp.pixel_size(&webp_lossless(300, 200)),
        Some((300, 200))
    );
    assert_eq!(
        ImageFormat::Webp.pixel_size(&webp_extended(2000, 1500)),
        Some((2000, 1500))
    );
}

#[test]
fn a_truncated_or_malformed_header_has_no_size() {
    assert_eq!(ImageFormat::Png.pixel_size(&test_png(8, 8)[..20]), None);
    assert_eq!(ImageFormat::Gif.pixel_size(&gif(8, 8)[..8]), None);
    assert_eq!(ImageFormat::Jpeg.pixel_size(&jpeg(8, 8)[..22]), None);
    assert_eq!(ImageFormat::Webp.pixel_size(&webp_lossy(8, 8)[..26]), None);
    // A PNG whose first chunk is not IHDR, a JPEG that reaches its data without a frame header.
    let mut not_ihdr = test_png(8, 8);
    not_ihdr[12] = b'X';
    assert_eq!(ImageFormat::Png.pixel_size(&not_ihdr), None);
    assert_eq!(
        ImageFormat::Jpeg.pixel_size(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]),
        None
    );
}

#[test]
fn a_picture_larger_than_the_limit_or_without_a_readable_size_is_rejected() {
    let side = MAX_AVATAR_PIXELS;
    let cases: Vec<(&str, Vec<u8>, bool)> = vec![
        ("png at the limit", test_png(side, side), true),
        ("png too wide", test_png(side + 1, 10), false),
        ("png too tall", test_png(10, side + 1), false),
        ("png of a huge canvas", test_png(60_000, 60_000), false),
        ("png of zero width", test_png(0, 10), false),
        ("jpeg too wide", jpeg(2000, 100), false),
        ("jpeg ok", jpeg(200, 200), true),
        ("gif too tall", gif(10, 4000), false),
        ("webp lossless too big", webp_lossless(5000, 5000), false),
        ("webp extended too big", webp_extended(2000, 2000), false),
        ("webp lossy ok", webp_lossy(200, 200), true),
        (
            "png cut inside the header",
            test_png(8, 8)[..20].to_vec(),
            false,
        ),
    ];

    for (name, body, accepted) in cases {
        let fake = picture_server(move |_| Reply::Image(200, body.clone()));
        let result = google(&fake).download_avatar(&format!("{}/photo/abc", fake.origin));

        assert_eq!(result.is_ok(), accepted, "{name}");
    }
}

#[test]
fn a_stalled_image_host_gives_up_at_the_avatar_timeout() {
    let stalled = picture_server(|_| {
        std::thread::sleep(Duration::from_millis(1500));

        Reply::Image(200, png())
    });
    let mut google = google(&stalled);
    google.set_avatar_timeout(Duration::from_millis(300));

    let started = Instant::now();
    let result = google.download_avatar(&format!("{}/photo/abc", stalled.origin));

    assert_eq!(result.err(), Some(Error::Unreachable));
    assert!(
        started.elapsed() < Duration::from_millis(1200),
        "the request must stop at its own limit, not wait for the host"
    );
}
