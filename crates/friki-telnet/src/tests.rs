use super::proto::*;
use super::*;
use tokio::io::duplex;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

fn opts(tls: bool, raw: bool) -> TelnetOptions {
    TelnetOptions {
        tls,
        raw,
        term: "xterm-256color".into(),
        connect_timeout_secs: 5,
        tls_revocation: Default::default(),
    }
}

fn run(session: &mut Session, parser: &mut Parser, bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
    session.process(parser.feed(bytes))
}

#[test]
fn parser_splits_data_commands_and_escapes() {
    let mut p = Parser::default();
    let items = p.feed(&[
        b'a', IAC, IAC, b'b', IAC, 253, 31, b'c', IAC, 250, 24, 1, IAC, 240,
    ]);
    assert_eq!(
        items,
        vec![
            Item::Data(vec![b'a', 255, b'b']),
            Item::Neg(253, 31),
            Item::Data(vec![b'c']),
            Item::Sub(vec![24, 1]),
        ]
    );
}

#[test]
fn parser_handles_split_chunks() {
    let mut p = Parser::default();
    assert!(p.feed(&[IAC]).is_empty());
    assert!(p.feed(&[253]).is_empty());
    assert_eq!(p.feed(&[31]), vec![Item::Neg(253, 31)]);
}

#[test]
fn naws_sent_on_do_and_on_resize_with_iac_escaped() {
    let mut s = Session::new("vt100", 80, 24);
    let mut p = Parser::default();
    let (_, reply) = run(&mut s, &mut p, &[IAC, 253, OPT_NAWS]);
    assert_eq!(
        reply,
        [
            IAC, 251, OPT_NAWS, IAC, 250, OPT_NAWS, 0, 80, 0, 24, IAC, 240
        ]
    );
    // 255 columnas: el byte 255 se duplica
    let sb = s.resize(255, 24).unwrap();
    assert_eq!(sb, [IAC, 250, OPT_NAWS, 0, IAC, IAC, 0, 24, IAC, 240]);
}

#[test]
fn resize_without_naws_sends_nothing() {
    let mut s = Session::new("vt100", 80, 24);
    assert!(s.resize(100, 30).is_none());
}

#[test]
fn ttype_answers_send() {
    let mut s = Session::new("vt100", 80, 24);
    let mut p = Parser::default();
    run(&mut s, &mut p, &[IAC, 253, OPT_TTYPE]);
    let (_, reply) = run(&mut s, &mut p, &[IAC, 250, OPT_TTYPE, 1, IAC, 240]);
    let mut want = vec![IAC, 250, OPT_TTYPE, 0];
    want.extend(b"vt100");
    want.extend([IAC, 240]);
    assert_eq!(reply, want);
}

#[test]
fn hostile_repeated_negotiation_never_loops() {
    let mut s = Session::new("vt100", 80, 24);
    let mut p = Parser::default();
    let mut flood = Vec::new();
    for _ in 0..1000 {
        flood.extend([
            IAC, 253, OPT_SGA, IAC, 251, OPT_ECHO, IAC, 253, 99, IAC, 251, 98,
        ]);
    }
    let (_, reply) = run(&mut s, &mut p, &flood);
    // WILL SGA, DO ECHO, WONT 99, DONT 98: una vez cada uno
    assert_eq!(
        reply,
        [
            IAC, 251, OPT_SGA, IAC, 253, OPT_ECHO, IAC, 252, 99, IAC, 254, 98
        ]
    );
    // DONT/WONT sobre lo ya apagado no generan respuesta
    let (_, reply) = run(&mut s, &mut p, &[IAC, 254, 99, IAC, 252, 98]);
    assert!(reply.is_empty());
}

#[test]
fn encode_escapes_iac_and_cr() {
    let mut s = Session::new("vt100", 80, 24);
    assert_eq!(s.encode(&[b'a', 255, b'\r']), [b'a', 255, 255, b'\r', 0]);
    let mut p = Parser::default();
    run(&mut s, &mut p, &[IAC, 253, OPT_BINARY]);
    assert_eq!(s.encode(b"\r"), b"\r");
}

#[test]
fn incoming_cr_nul_is_cr() {
    let mut s = Session::new("vt100", 80, 24);
    let mut p = Parser::default();
    let (d, _) = run(&mut s, &mut p, b"a\r\0b\r");
    assert_eq!(d, b"a\rb\r");
    let (d, _) = run(&mut s, &mut p, b"\0c");
    assert_eq!(d, b"c");
}

#[tokio::test]
async fn stream_negotiates_and_delivers_data() {
    let (client, mut server) = duplex(4096);
    let (w, mut r) = start(client, &opts(false, false), 80, 24, None);
    server
        .write_all(&[IAC, 253, OPT_NAWS, b'h', b'i'])
        .await
        .unwrap();
    assert_eq!(
        r.next_event().await,
        Some(StreamEvent::Data(b"hi".to_vec()))
    );
    let mut got = [0u8; 12];
    server.read_exact(&mut got).await.unwrap();
    assert_eq!(&got[..3], [IAC, 251, OPT_NAWS]);
    w.resize(100, 40).await.unwrap();
    let mut sb = [0u8; 9];
    server.read_exact(&mut sb).await.unwrap();
    assert_eq!(sb, [IAC, 250, OPT_NAWS, 0, 100, 0, 40, IAC, 240]);
    w.write(b"x\r").await.unwrap();
    let mut x = [0u8; 3];
    server.read_exact(&mut x).await.unwrap();
    assert_eq!(x, [b'x', b'\r', 0]);
    drop(server);
    assert_eq!(r.next_event().await, Some(StreamEvent::Closed));
}

#[tokio::test]
async fn raw_mode_passes_bytes_untouched() {
    let (client, mut server) = duplex(4096);
    let (w, mut r) = start(client, &opts(false, true), 80, 24, None);
    server.write_all(&[IAC, 253, 1, b'z']).await.unwrap();
    assert_eq!(
        r.next_event().await,
        Some(StreamEvent::Data(vec![IAC, 253, 1, b'z']))
    );
    w.write(&[255, b'\r']).await.unwrap();
    let mut x = [0u8; 2];
    server.read_exact(&mut x).await.unwrap();
    assert_eq!(x, [255, b'\r']);
}

#[tokio::test]
async fn dropping_writer_and_reader_closes_socket() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let (w, r) = connect("127.0.0.1", port, &opts(false, true), 80, 24)
        .await
        .unwrap();
    let (mut srv, _) = l.accept().await.unwrap();
    drop((w, r));
    let mut b = [0u8; 8];
    let n = tokio::time::timeout(Duration::from_secs(1), srv.read(&mut b))
        .await
        .expect("el servidor debe ver EOF en <1 s")
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn write_to_stuck_peer_never_blocks() {
    let (client, _server) = duplex(64); // el otro lado no lee
    let (w, _r) = start(client, &opts(false, true), 80, 24, None);
    let t = std::time::Instant::now();
    let mut full = false;
    for _ in 0..1000 {
        if let Err(e) = w.write(&[b'x'; 1024]).await {
            assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
            full = true;
            break;
        }
    }
    assert!(full && t.elapsed() < Duration::from_millis(200));
}

// ---- TLS con servidor local de prueba ----

struct TestCert {
    der: CertificateDer<'static>,
    key: Vec<u8>,
}

fn cert_for(name: &str) -> TestCert {
    let ck = rcgen::generate_simple_self_signed(vec![name.to_owned()]).unwrap();
    TestCert {
        der: ck.cert.der().clone(),
        key: ck.signing_key.serialize_der(),
    }
}

/// Servidor TLS que saluda con "hola" y cierra. Devuelve el puerto.
async fn tls_server(c: &TestCert) -> u16 {
    tls_server_with(c, false).await
}

/// Con `info`, en vez de "hola" envía lo que el servidor vio: `sni=<nombre> alpn=<protocolo>`.
async fn tls_server_with(c: &TestCert, info: bool) -> u16 {
    #[allow(deprecated)] // ver friki-telnet/src/lib.rs
    let cfg = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![c.der.clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(c.key.clone())),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(cfg));
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((s, _)) = l.accept().await else { return };
            let a = acceptor.clone();
            tokio::spawn(async move {
                if let Ok(mut t) = a.accept(s).await {
                    let hello = if info {
                        let c = t.get_ref().1;
                        format!(
                            "sni={:?} alpn={:?}",
                            c.server_name(),
                            c.alpn_protocol().map(<[u8]>::to_vec)
                        )
                        .into_bytes()
                    } else {
                        b"hola".to_vec()
                    };
                    let _ = t.write_all(&hello).await;
                    let _ = t.flush().await;
                    let mut b = [0u8; 1];
                    let _ = t.read(&mut b).await;
                }
            });
        }
    });
    port
}

fn roots_with(c: &TestCert) -> RootCertStore {
    let mut r = RootCertStore::empty();
    r.add(c.der.clone()).unwrap();
    r
}

#[tokio::test]
async fn tls_accepts_trusted_cert_with_matching_name() {
    let c = cert_for("localhost");
    let port = tls_server(&c).await;
    let (_w, mut r) = connect_with(
        "localhost",
        port,
        &opts(true, true),
        80,
        24,
        Some(roots_with(&c)),
    )
    .await
    .unwrap();
    assert_eq!(
        r.next_event().await,
        Some(StreamEvent::Data(b"hola".to_vec()))
    );
}

#[tokio::test]
async fn tls_rejects_wrong_name() {
    let c = cert_for("otro.example");
    let port = tls_server(&c).await;
    let r = connect_with(
        "localhost",
        port,
        &opts(true, true),
        80,
        24,
        Some(roots_with(&c)),
    )
    .await;
    assert!(r.is_err());
}

#[tokio::test]
async fn tls_rejects_unknown_ca_with_system_roots() {
    let c = cert_for("localhost");
    let port = tls_server(&c).await;
    // `connect` público usa solo las raíces del sistema: el certificado propio no es de confianza
    let r = connect("localhost", port, &opts(true, true), 80, 24).await;
    assert!(r.is_err());
}

async fn first_data(r: &mut Box<dyn StreamReader>) -> String {
    match r.next_event().await {
        Some(StreamEvent::Data(d)) => String::from_utf8_lossy(&d).into_owned(),
        e => panic!("evento inesperado: {e:?}"),
    }
}

#[tokio::test]
async fn tls_sends_sni_for_dns_names_and_no_alpn() {
    let c = cert_for("localhost");
    let port = tls_server_with(&c, true).await;
    let (_w, mut r) = connect_with(
        "localhost",
        port,
        &opts(true, true),
        80,
        24,
        Some(roots_with(&c)),
    )
    .await
    .unwrap();
    assert_eq!(
        first_data(&mut r).await,
        "sni=Some(\"localhost\") alpn=None"
    );
}

#[tokio::test]
async fn tls_sends_no_sni_for_ip_addresses() {
    let c = cert_for("127.0.0.1");
    let port = tls_server_with(&c, true).await;
    let (_w, mut r) = connect_with(
        "127.0.0.1",
        port,
        &opts(true, true),
        80,
        24,
        Some(roots_with(&c)),
    )
    .await
    .unwrap();
    assert_eq!(first_data(&mut r).await, "sni=None alpn=None");
}

// ---- Revocación por CRL ----

mod revocacion {
    use super::*;
    use friki_core::config::{RevocationMode, TlsRevocation};
    use rcgen::{
        BasicConstraints, CertificateParams, CertificateRevocationListParams, DnType, IsCa, Issuer,
        KeyIdMethod, KeyPair, KeyUsagePurpose, RevokedCertParams, SerialNumber, date_time_ymd,
    };

    const SERIE: u64 = 7;

    fn nueva_ca(nombre: &str) -> (CertificateDer<'static>, Issuer<'static, KeyPair>) {
        let key = KeyPair::generate().unwrap();
        let mut p = CertificateParams::new(vec![]).unwrap();
        p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        p.distinguished_name.push(DnType::CommonName, nombre);
        let cert = p.self_signed(&key).unwrap();
        (cert.der().clone(), Issuer::new(p, key))
    }

    fn hoja(ca: &Issuer<'static, KeyPair>) -> TestCert {
        let key = KeyPair::generate().unwrap();
        let mut p = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
        p.serial_number = Some(SerialNumber::from(SERIE));
        let cert = p.signed_by(&key, ca).unwrap();
        TestCert {
            der: cert.der().clone(),
            key: key.serialize_der(),
        }
    }

    /// Escribe una CRL firmada por `ca` que revoca la serie indicada; devuelve el fichero.
    fn crl(ca: &Issuer<'static, KeyPair>, revoca: u64, n: &str) -> std::path::PathBuf {
        let p = CertificateRevocationListParams {
            this_update: date_time_ymd(2020, 1, 1),
            next_update: date_time_ymd(2099, 1, 1),
            crl_number: SerialNumber::from(1u64),
            issuing_distribution_point: None,
            revoked_certs: vec![RevokedCertParams {
                serial_number: SerialNumber::from(revoca),
                revocation_time: date_time_ymd(2024, 1, 1),
                reason_code: None,
                invalidity_date: None,
            }],
            key_identifier_method: KeyIdMethod::Sha256,
        };
        let f = std::env::temp_dir().join(format!("friki-crl-{}-{n}.pem", std::process::id()));
        std::fs::write(&f, p.signed_by(ca).unwrap().pem().unwrap()).unwrap();
        f
    }

    async fn conecta(
        ca: &CertificateDer<'static>,
        c: &TestCert,
        mode: RevocationMode,
        crls: Vec<std::path::PathBuf>,
    ) -> io::Result<(String, Stream)> {
        let port = tls_server(c).await;
        let mut o = opts(true, true);
        o.tls_revocation = TlsRevocation {
            mode,
            crl_files: crls.clone(),
        };
        let mut roots = RootCertStore::empty();
        roots.add(ca.clone()).unwrap();
        let r = connect_with("localhost", port, &o, 80, 24, Some(roots)).await;
        for f in crls {
            let _ = std::fs::remove_file(f);
        }
        let mut s = r?;
        let d = first_data(&mut s.1).await;
        Ok((d, s))
    }

    #[tokio::test]
    async fn revoked_cert_is_rejected_in_both_modes() {
        let (ca_der, ca) = nueva_ca("CA A");
        let c = hoja(&ca);
        for (m, n) in [(RevocationMode::Strict, "r1"), (RevocationMode::Soft, "r2")] {
            let r = conecta(&ca_der, &c, m, vec![crl(&ca, SERIE, n)]).await;
            let e = r
                .err()
                .unwrap_or_else(|| panic!("{m:?} debía rechazar el certificado revocado"));
            assert!(e.to_string().contains("Revoked"), "{e}");
        }
    }

    #[tokio::test]
    async fn non_revoked_cert_is_accepted() {
        let (ca_der, ca) = nueva_ca("CA A");
        let c = hoja(&ca);
        let (d, _s) = conecta(
            &ca_der,
            &c,
            RevocationMode::Strict,
            vec![crl(&ca, 99, "ok")],
        )
        .await
        .unwrap();
        assert_eq!(d, "hola");
    }

    #[tokio::test]
    async fn unknown_status_strict_rejects_soft_accepts_and_notices() {
        let (ca_der, ca) = nueva_ca("CA A");
        let (_, otra) = nueva_ca("CA B");
        let c = hoja(&ca);
        // La CRL es de otra CA: no cubre al emisor del certificado.
        let r = conecta(
            &ca_der,
            &c,
            RevocationMode::Strict,
            vec![crl(&otra, 99, "u1")],
        )
        .await;
        assert!(r.is_err());
        let (d, _s) = conecta(
            &ca_der,
            &c,
            RevocationMode::Soft,
            vec![crl(&otra, 99, "u2")],
        )
        .await
        .unwrap();
        assert!(d.contains("[friki]") && d.contains("revocación"), "{d}");
    }

    #[tokio::test]
    async fn revocation_without_crl_files_is_a_hard_error() {
        let (ca_der, ca) = nueva_ca("CA A");
        let c = hoja(&ca);
        let r = conecta(&ca_der, &c, RevocationMode::Soft, vec![]).await;
        assert!(r.is_err());
    }

    #[tokio::test]
    async fn missing_crl_file_is_a_hard_error() {
        let (ca_der, ca) = nueva_ca("CA A");
        let c = hoja(&ca);
        let r = conecta(
            &ca_der,
            &c,
            RevocationMode::Soft,
            vec!["/no/existe.pem".into()],
        )
        .await;
        assert!(r.is_err());
    }
}

// ---- Integración con telnetd en Docker (scripts/test-telnetd.sh up) ----

#[tokio::test]
#[ignore = "necesita FRIKI_TEST_TELNET_PORT (scripts/test-telnetd.sh up)"]
async fn docker_telnetd_echo() {
    let port: u16 = std::env::var("FRIKI_TEST_TELNET_PORT")
        .expect("FRIKI_TEST_TELNET_PORT")
        .parse()
        .unwrap();
    let (w, mut r) = connect("127.0.0.1", port, &opts(false, false), 80, 24)
        .await
        .unwrap();
    w.write(b"echo $((6*7))ok\r").await.unwrap();
    let mut seen = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        let Ok(Some(StreamEvent::Data(d))) =
            tokio::time::timeout(Duration::from_secs(2), r.next_event()).await
        else {
            continue;
        };
        seen.extend(d);
        if String::from_utf8_lossy(&seen).contains("42ok\r\n") {
            return;
        }
    }
    panic!("sin respuesta: {:?}", String::from_utf8_lossy(&seen));
}

#[tokio::test]
async fn sin_tls_avisa_en_telnet_y_no_en_raw() {
    for raw in [false, true] {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            s.write_all(b"z").await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        });
        let (_w, mut r) = connect("127.0.0.1", port, &opts(false, raw), 80, 24)
            .await
            .unwrap();
        let Some(StreamEvent::Data(first)) = r.next_event().await else {
            panic!("sin datos");
        };
        let aviso = String::from_utf8_lossy(&first).contains("sin TLS");
        assert_eq!(aviso, !raw, "raw={raw}: {first:?}");
    }
}
