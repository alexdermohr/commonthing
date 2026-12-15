//! Exercise the real request over loopback TLS. All keys are ephemeral.
use super::*;
use openssl::{
    asn1::Asn1Time,
    bn::BigNumContext,
    derive::Deriver,
    ec::{EcGroup, EcKey, EcPoint, PointConversionForm},
    hash::MessageDigest,
    nid::Nid,
    pkey::{PKey, Private},
    sign::Signer as Hmac,
    ssl::{SslAcceptor, SslMethod, SslStream},
    symm::{decrypt_aead, Cipher},
    x509::{extension::SubjectAlternativeName, X509NameBuilder, X509},
};
use p256::ecdsa::{signature::Verifier, VerifyingKey};
use std::io::{BufRead, BufReader, Read, Write};
use tokio::net::TcpListener;

const HOST: &str = "push.example.invalid";
const ENDPOINT: &str = "https://push.example.invalid/send/subscription";
const CONVERSATION: &str = "11111111-1111-4111-8111-111111111111";

// RFC 5869: each requested output fits in the first SHA-256 block.
fn mac(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let key = PKey::hmac(key).unwrap();
    let mut signer = Hmac::new(MessageDigest::sha256(), &key).unwrap();
    for part in parts {
        signer.update(part).unwrap();
    }
    signer.sign_to_vec().unwrap()
}

// Independent of ece: decode the single RFC 8188 record required by RFC 8291.
fn decrypt_hint(receiver: &EcKey<Private>, auth: &[u8], body: &[u8]) -> Vec<u8> {
    assert!(body.len() > 86 + 16);
    let salt = &body[..16];
    let record_size = u32::from_be_bytes(body[16..20].try_into().unwrap()) as usize;
    assert_eq!(body[20], 65);
    let sender = &body[21..86];
    assert_eq!(sender[0], 4);
    let record = &body[86..];
    assert!(record.len() <= record_size);
    let group = receiver.group();
    let mut ctx = BigNumContext::new().unwrap();
    let ua = receiver
        .public_key()
        .to_bytes(group, PointConversionForm::UNCOMPRESSED, &mut ctx)
        .unwrap();
    let point = EcPoint::from_bytes(group, sender, &mut ctx).unwrap();
    let peer = PKey::from_ec_key(EcKey::from_public_key(group, &point).unwrap()).unwrap();
    let private = PKey::from_ec_key(receiver.clone()).unwrap();
    let mut ecdh = Deriver::new(&private).unwrap();
    ecdh.set_peer(&peer).unwrap();
    let shared = ecdh.derive_to_vec().unwrap();
    let prk_key = mac(auth, &[&shared]);
    let ikm = mac(&prk_key, &[b"WebPush: info\0", &ua, sender, &[1]]);
    let prk = mac(salt, &[&ikm]);
    let key = mac(&prk, &[b"Content-Encoding: aes128gcm\0\x01"]);
    let nonce = mac(&prk, &[b"Content-Encoding: nonce\0\x01"]);
    let (ciphertext, tag) = record.split_at(record.len() - 16);
    let mut clear = decrypt_aead(
        Cipher::aes_128_gcm(),
        &key[..16],
        Some(&nonce[..12]),
        &[],
        ciphertext,
        tag,
    )
    .unwrap();
    let delimiter = clear.iter().rposition(|b| *b != 0).unwrap();
    assert_eq!(clear[delimiter], 2);
    clear.truncate(delimiter);
    clear
}

fn provider() -> (SslAcceptor, reqwest::Certificate) {
    let curve = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    let key = PKey::from_ec_key(EcKey::generate(&curve).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", HOST).unwrap();
    let name = name.build();
    let mut cert = X509::builder().unwrap();
    cert.set_version(2).unwrap();
    cert.set_serial_number(
        &openssl::bn::BigNum::from_u32(1)
            .unwrap()
            .to_asn1_integer()
            .unwrap(),
    )
    .unwrap();
    cert.set_subject_name(&name).unwrap();
    cert.set_issuer_name(&name).unwrap();
    cert.set_pubkey(&key).unwrap();
    cert.set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    cert.set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    let san = SubjectAlternativeName::new()
        .dns(HOST)
        .build(&cert.x509v3_context(None, None))
        .unwrap();
    cert.append_extension(san).unwrap();
    cert.sign(&key, MessageDigest::sha256()).unwrap();
    let cert = cert.build();
    let mut tls = SslAcceptor::mozilla_intermediate(SslMethod::tls_server()).unwrap();
    tls.set_private_key(&key).unwrap();
    tls.set_certificate(&cert).unwrap();
    (
        tls.build(),
        reqwest::Certificate::from_der(&cert.to_der().unwrap()).unwrap(),
    )
}

fn capture(
    tls: Arc<SslAcceptor>,
    socket: std::net::TcpStream,
) -> (SslStream<std::net::TcpStream>, HeaderMap, Vec<u8>) {
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(tls.accept(socket).unwrap());
    let mut lines = reader.by_ref().lines();
    assert!(lines.next().unwrap().unwrap() == "POST /send/subscription HTTP/1.1");
    let mut headers = HeaderMap::new();
    for line in lines {
        let line = line.unwrap();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap();
        let name = axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap();
        assert!(headers
            .insert(name, value.trim().parse().unwrap())
            .is_none());
    }
    let size: usize = headers["content-length"].to_str().unwrap().parse().unwrap();
    assert!(size <= 4096);
    let mut body = vec![0; size];
    reader.read_exact(&mut body).unwrap();
    (reader.into_inner(), headers, body)
}

fn verify_request(
    headers: &HeaderMap,
    body: &[u8],
    service: &WebPushService,
    receiver: &EcKey<Private>,
    auth: &[u8],
) {
    assert_eq!(headers["host"], HOST);
    assert_eq!(headers["content-encoding"], "aes128gcm");
    assert_eq!(headers["content-type"], "application/octet-stream");
    assert_eq!(headers["ttl"], "21600");
    let (token, key) = headers["authorization"]
        .to_str()
        .unwrap()
        .strip_prefix("vapid t=")
        .unwrap()
        .split_once(", k=")
        .unwrap();
    assert!(key == service.public_key());
    let verifier = VerifyingKey::from_sec1_bytes(&URL_SAFE_NO_PAD.decode(key).unwrap()).unwrap();
    let (input, sig) = token.rsplit_once('.').unwrap();
    let signature = Signature::from_slice(&URL_SAFE_NO_PAD.decode(sig).unwrap()).unwrap();
    verifier.verify(input.as_bytes(), &signature).unwrap();
    let (header, claims) = input.split_once('.').unwrap();
    let decode = |segment: &str| {
        serde_json::from_slice::<serde_json::Value>(&URL_SAFE_NO_PAD.decode(segment).unwrap())
            .unwrap()
    };
    assert!(decode(header)["alg"] == "ES256");
    let claims = decode(claims);
    assert!(claims["aud"] == "https://push.example.invalid");
    assert!(claims["sub"] == "mailto:betrieb@example.invalid");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!((now + 1..=now + 21600).contains(&claims["exp"].as_u64().unwrap()));

    for marker in [
        CONVERSATION,
        "Neue private Nachricht",
        "direct_message",
        "account_id",
        "author",
    ] {
        assert!(!body.windows(marker.len()).any(|w| w == marker.as_bytes()));
    }
    let clear = decrypt_hint(receiver, auth, body);
    let hint: serde_json::Value = serde_json::from_slice(&clear).unwrap();
    // Exact equality excludes extra sender, account or message fields.
    assert!(
        hint == json!({
            "version": 1, "kind": "direct_message", "title": "commonThing",
            "body": "Neue private Nachricht", "url": format!("/nachrichten?id={CONVERSATION}"),
            "tag": format!("direct-message:{CONVERSATION}")
        })
    );
}

#[tokio::test]
async fn web_push_https_request_and_provider_outcomes() {
    use tokio::time::{advance, pause, timeout};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (tls, root) = provider();
    let tls = Arc::new(tls);
    let mut service = WebPushService::from_parts(
        &URL_SAFE_NO_PAD.encode([1u8; 32]),
        "mailto:betrieb@example.invalid",
        HOST,
    )
    .unwrap();
    service.client = WebPushService::client_builder()
        .no_proxy()
        .resolve(HOST, listener.local_addr().unwrap())
        .add_root_certificate(root)
        .build()
        .unwrap();
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    let receiver = EcKey::generate(&group).unwrap();
    let mut ctx = BigNumContext::new().unwrap();
    let public = receiver
        .public_key()
        .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut ctx)
        .unwrap();
    let mut auth = [0u8; 16];
    openssl::rand::rand_bytes(&mut auth).unwrap();
    for code in [202, 503, 410, 307, 0] {
        let client = service.clone();
        let p256dh = URL_SAFE_NO_PAD.encode(&public);
        let secret = URL_SAFE_NO_PAD.encode(auth);
        let mut send = tokio::spawn(async move {
            client
                .send_private_message_hint(ENDPOINT, &p256dh, &secret, CONVERSATION)
                .await
        });
        let (socket, _) = timeout(Duration::from_secs(5), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let tls = tls.clone();
        let (mut stream, headers, body) =
            tokio::task::spawn_blocking(move || capture(tls, socket.into_std().unwrap()))
                .await
                .unwrap();
        if code == 202 {
            verify_request(&headers, &body, &service, &receiver, &auth);
        }
        if code == 0 {
            // Withhold the response. Advance only after TLS and the POST are complete.
            pause();
            advance(Duration::from_secs(16)).await;
            let result = timeout(Duration::from_secs(1), send)
                .await
                .unwrap()
                .unwrap();
            let Err(error) = result else {
                panic!("expected provider timeout")
            };
            assert!(error
                .downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_timeout));
            break;
        }
        let location = if code == 307 {
            "Location: /must-not-follow\r\n"
        } else {
            ""
        };
        write!(
            stream,
            "HTTP/1.1 {code} Test\r\n{location}Content-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let outcome = tokio::select! {
            result = &mut send => result.unwrap().unwrap(),
            _ = listener.accept() => panic!("unexpected second request"),
            _ = tokio::time::sleep(Duration::from_secs(3)) => panic!("provider response not consumed"),
        };
        assert!(matches!(
            (code, outcome),
            (202, PushSendOutcome::Sent)
                | (503, PushSendOutcome::Retry(_))
                | (410, PushSendOutcome::Gone(_))
                | (307, PushSendOutcome::Quarantined(_))
        ));
    }
}
