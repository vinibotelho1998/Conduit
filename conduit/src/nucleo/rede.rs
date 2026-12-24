//! A ligação com o servidor: endereço, conexão, proxy e TLS. Tudo pode ser interrompido.
use super::{envio::Certificados, x509};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base::processo::Parar;
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, StreamOwned,
    client::{
        ResolvesClientCert, WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{CryptoProvider, ring as cifras},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    sign::CertifiedKey,
};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    path::Path,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Tempo para abrir a conexão. Só isso tem teto: depois de ligado, espera-se a resposta.
const CONEXAO: Duration = Duration::from_secs(30);

/// Quem mandou parar foi a pessoa, e não um erro.
#[derive(Debug)]
pub struct Parado;
impl std::fmt::Display for Parado {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "envio cancelado")
    }
}
impl std::error::Error for Parado {}

#[derive(Debug)]
pub struct Demorou(pub Duration);
impl std::fmt::Display for Demorou {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sem resposta por {} s", self.0.as_secs_f32())
    }
}
impl std::error::Error for Demorou {}

/// Um soquete que não prende: espera em pedaços e olha se mandaram parar.
pub struct Fio {
    s: TcpStream,
    parar: Parar,
    limite: Option<Duration>,
}

impl Fio {
    fn novo(s: TcpStream, parar: Parar, limite: Option<Duration>) -> io::Result<Self> {
        s.set_nonblocking(true)?;
        let _ = s.set_nodelay(true);
        Ok(Self { s, parar, limite })
    }

    fn insistir<R>(&mut self, escrever: bool, mut f: impl FnMut(&mut TcpStream) -> io::Result<R>) -> io::Result<R> {
        let comeco = Instant::now();
        loop {
            match f(&mut self.s) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                r => return r,
            }
            if self.parar.pedido() {
                return Err(io::Error::other(Parado));
            }
            if let Some(l) = self.limite.filter(|l| comeco.elapsed() > *l) {
                return Err(io::Error::other(Demorou(l)));
            }
            esperar(&self.s, escrever, 60);
        }
    }
}

impl Read for Fio {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.insistir(false, |s| s.read(b))
    }
}

impl Write for Fio {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.insistir(true, |s| s.write(b))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Espera o soquete ficar pronto, no máximo `ms`.
#[cfg(unix)]
fn esperar(s: &TcpStream, escrever: bool, ms: i32) {
    use std::os::fd::AsRawFd;
    let mut p = libc::pollfd { fd: s.as_raw_fd(), events: if escrever { libc::POLLOUT } else { libc::POLLIN }, revents: 0 };
    // SAFETY: um único pollfd, vivo durante a chamada.
    unsafe { libc::poll(&mut p, 1, ms) };
}

#[cfg(windows)]
fn esperar(s: &TcpStream, escrever: bool, ms: i32) {
    use std::os::windows::io::AsRawSocket;
    use windows::Win32::Networking::WinSock::{POLLRDNORM, POLLWRNORM, SOCKET, WSAPOLLFD, WSAPoll};
    let mut p = WSAPOLLFD { fd: SOCKET(s.as_raw_socket() as usize), events: if escrever { POLLWRNORM } else { POLLRDNORM }, revents: Default::default() };
    // SAFETY: um único pollfd, vivo durante a chamada.
    unsafe { WSAPoll(&mut p, 1, ms) };
}

pub enum Canal {
    Claro(Fio),
    Tls(Box<StreamOwned<ClientConnection, Fio>>),
}

impl Read for Canal {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Claro(f) => f.read(b),
            Self::Tls(t) => t.read(b),
        }
    }
}

impl Write for Canal {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Self::Claro(f) => f.write(b),
            Self::Tls(t) => t.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Claro(f) => f.flush(),
            Self::Tls(t) => t.flush(),
        }
    }
}

/// Roda algo que não sabe parar numa thread à parte, e larga dela se mandarem.
fn ao_lado<R: Send + 'static>(parar: &Parar, prazo: Duration, f: impl FnOnce() -> R + Send + 'static) -> Result<R> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || drop(tx.send(f())));
    let comeco = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(r) => return Ok(r),
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("a thread caiu"),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if parar.pedido() {
            bail!(Parado);
        }
        ensure!(comeco.elapsed() < prazo, Demorou(prazo));
    }
}

/// Descobre os endereços, alternando IPv6 e IPv4.
pub fn endereco(host: &str, porta: u16, parar: &Parar) -> Result<Vec<SocketAddr>> {
    let nome = host.trim_matches(['[', ']']).to_owned();
    let achados = ao_lado(parar, CONEXAO, move || (nome.as_str(), porta).to_socket_addrs().map(Vec::from_iter))?;
    let v = achados.map_err(|e| anyhow!(e).context(SemEndereco(host.to_owned())))?;
    ensure!(!v.is_empty(), SemEndereco(host.to_owned()));
    let primeiro = v[0].is_ipv6();
    let (mut a, mut b): (Vec<_>, Vec<_>) = v.into_iter().partition(|x| x.is_ipv6() == primeiro);
    let mut saida = Vec::new();
    while !a.is_empty() || !b.is_empty() {
        saida.extend((!a.is_empty()).then(|| a.remove(0)));
        saida.extend((!b.is_empty()).then(|| b.remove(0)));
    }
    saida.dedup();
    Ok(saida)
}

#[derive(Debug)]
pub struct SemEndereco(pub String);
impl std::fmt::Display for SemEndereco {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "o endereço {} não existe", self.0)
    }
}
impl std::error::Error for SemEndereco {}

/// Liga no primeiro endereço que atender. Cada um tem um quarto de segundo de vantagem sobre o
/// seguinte, para um IPv6 mudo não segurar o envio.
pub fn ligar(enderecos: &[SocketAddr], parar: &Parar, limite: Option<Duration>) -> Result<(Fio, SocketAddr)> {
    let (tx, rx) = mpsc::channel();
    let comeco = Instant::now();
    let (mut lancados, mut falhas) = (0, 0);
    let mut erro = anyhow!("nenhum endereço");
    loop {
        let vez = Duration::from_millis(250) * lancados as u32;
        if lancados < enderecos.len() && (comeco.elapsed() >= vez || falhas == lancados) {
            let (tx, a) = (tx.clone(), enderecos[lancados]);
            std::thread::spawn(move || drop(tx.send((a, TcpStream::connect_timeout(&a, CONEXAO)))));
            lancados += 1;
        }
        match rx.recv_timeout(Duration::from_millis(30)) {
            Ok((a, Ok(s))) => return Ok((Fio::novo(s, parar.clone(), limite)?, a)),
            Ok((a, Err(e))) => {
                falhas += 1;
                erro = anyhow!(e).context(format!("ao ligar em {a}"));
                if falhas == enderecos.len() {
                    return Err(erro);
                }
            }
            Err(_) => {}
        }
        if parar.pedido() {
            bail!(Parado);
        }
        if comeco.elapsed() > CONEXAO + Duration::from_secs(1) {
            return Err(erro.context(Demorou(CONEXAO)));
        }
    }
}

// ---------------------------------------------------------------------------------------- proxy

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Proxy {
    /// O das variáveis de ambiente, ou o do Windows.
    #[default]
    Sistema,
    Nenhum,
    Fixo(String),
}

impl Proxy {
    /// O proxy que vale para este endereço.
    pub fn para(&self, https: bool, host: &str, porta: u16) -> Option<String> {
        let var = |n: &str| std::env::var(n).or_else(|_| std::env::var(n.to_uppercase())).ok().filter(|v| !v.trim().is_empty());
        let (proxy, fora) = match self {
            Self::Nenhum => return None,
            Self::Fixo(p) => (Some(p.trim().to_owned()).filter(|p| !p.is_empty()), var("no_proxy").unwrap_or_default()),
            Self::Sistema => {
                let v = var(if https { "https_proxy" } else { "http_proxy" }).or_else(|| var("all_proxy"));
                match v {
                    Some(v) => (Some(v), var("no_proxy").unwrap_or_default()),
                    None => do_windows(https).map_or((None, String::new()), |(p, f)| (Some(p), f)),
                }
            }
        };
        let p = proxy?;
        (!fora_do_proxy(&fora, host, porta)).then(|| if p.contains("://") { p } else { format!("http://{p}") })
    }
}

fn fora_do_proxy(lista: &str, host: &str, porta: u16) -> bool {
    let host = host.trim_matches(['[', ']']).to_lowercase();
    lista.split([',', ';']).map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).any(|t| {
        if t == "*" || (t == "<local>" && !host.contains('.')) {
            return true;
        }
        let (nome, p) = t.rsplit_once(':').filter(|(n, p)| !n.contains(':') && p.parse::<u16>().is_ok()).map_or((t.as_str(), None), |(n, p)| (n, p.parse().ok()));
        let nome = nome.trim_start_matches('*').trim_start_matches('.');
        p.is_none_or(|p: u16| p == porta) && (host == nome || host.ends_with(&format!(".{nome}")))
    })
}

#[cfg(not(windows))]
fn do_windows(_: bool) -> Option<(String, String)> {
    None
}

/// O proxy das opções da Internet do Windows.
#[cfg(windows)]
fn do_windows(https: bool) -> Option<(String, String)> {
    use windows::{
        Win32::System::Registry::{HKEY_CURRENT_USER, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
        core::{HSTRING, w},
    };
    let chave = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let texto = |nome: &str| {
        let mut b = vec![0u16; 4096];
        let mut n = (b.len() * 2) as u32;
        let mut tipo = REG_VALUE_TYPE::default();
        // SAFETY: o tamanho passado é o do buffer, em bytes.
        unsafe { RegGetValueW(HKEY_CURRENT_USER, chave, &HSTRING::from(nome), RRF_RT_REG_SZ, Some(&mut tipo), Some(b.as_mut_ptr().cast()), Some(&mut n)) }.ok().ok()?;
        Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
    };
    let (mut ligado, mut n) = (0u32, 4u32);
    // SAFETY: um DWORD cabe em quatro bytes.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, chave, w!("ProxyEnable"), RRF_RT_REG_DWORD, None, Some((&raw mut ligado).cast()), Some(&mut n)) }.ok().ok()?;
    let p = texto("ProxyServer").filter(|p| ligado != 0 && !p.is_empty())?;
    let quer = if https { "https=" } else { "http=" };
    let p = if p.contains('=') { p.split(';').find_map(|x| x.strip_prefix(quer))?.to_owned() } else { p };
    Some((p, texto("ProxyOverride").unwrap_or_default()))
}

/// Pede ao proxy um túnel até o destino. Serve para proxy HTTP e SOCKS5.
pub fn atravessar(fio: &mut Fio, proxy: &url::Url, host: &str, porta: u16) -> Result<()> {
    if proxy.scheme().starts_with("socks") {
        return socks(fio, proxy, host.trim_matches(['[', ']']), porta).context("o proxy SOCKS recusou");
    }
    let senha = credencial(proxy).map(|c| format!("Proxy-Authorization: Basic {c}\r\n")).unwrap_or_default();
    write!(fio, "CONNECT {host}:{porta} HTTP/1.1\r\nHost: {host}:{porta}\r\n{senha}\r\n")?;
    let mut v = Vec::new();
    let mut b = [0];
    // De um em um: o que vem depois da linha vazia já é do destino.
    while !v.ends_with(b"\r\n\r\n") {
        ensure!(v.len() < 65536 && fio.read(&mut b)? == 1, "o proxy fechou a conexão");
        v.push(b[0]);
    }
    let t = String::from_utf8_lossy(&v);
    let linha = t.lines().next().unwrap_or_default();
    let status: u16 = linha.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    ensure!((200..300).contains(&status), "o proxy respondeu {linha}");
    Ok(())
}

/// `usuário:senha` do endereço, em base64.
pub fn credencial(u: &url::Url) -> Option<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let d = |t: &str| super::modelo::decodificar(&t.replace('+', "%2B"));
    (!u.username().is_empty()).then(|| STANDARD.encode(format!("{}:{}", d(u.username()), d(u.password().unwrap_or_default()))))
}

fn socks(f: &mut Fio, proxy: &url::Url, host: &str, porta: u16) -> Result<()> {
    let com_senha = !proxy.username().is_empty();
    f.write_all(if com_senha { &[5, 2, 0, 2] } else { &[5, 1, 0] })?;
    let mut r = [0; 2];
    f.read_exact(&mut r)?;
    if r == [5, 2] && com_senha {
        let d = |t: &str| super::modelo::decodificar(&t.replace('+', "%2B"));
        let (u, s) = (d(proxy.username()), d(proxy.password().unwrap_or_default()));
        ensure!(u.len() < 256 && s.len() < 256, "usuário ou senha longos demais");
        f.write_all(&[&[1, u.len() as u8], u.as_bytes(), &[s.len() as u8], s.as_bytes()].concat())?;
        f.read_exact(&mut r)?;
        ensure!(r[1] == 0, "usuário ou senha não conferem");
    } else {
        ensure!(r == [5, 0], "nenhum jeito de entrar serve");
    }
    ensure!(host.len() < 256, "nome longo demais");
    f.write_all(&[&[5, 1, 0, 3, host.len() as u8], host.as_bytes(), &porta.to_be_bytes()].concat())?;
    let mut c = [0; 4];
    f.read_exact(&mut c)?;
    ensure!(c[1] == 0, "código {}", c[1]);
    let mut n = [0];
    let resto = match c[3] {
        1 => 4,
        4 => 16,
        _ => {
            f.read_exact(&mut n)?;
            n[0] as usize
        }
    };
    f.read_exact(&mut vec![0; resto + 2])?;
    Ok(())
}

// ------------------------------------------------------------------------------------------ tls

/// Confere o servidor e guarda o certificado que ele mostrou, tendo passado ou não.
#[derive(Debug)]
struct Conferente {
    dentro: Option<Arc<WebPkiServerVerifier>>,
    /// Certificados que a pessoa apontou. O do próprio servidor vale, mesmo assinado por ele mesmo.
    fixos: Vec<Vec<u8>>,
    provedor: Arc<CryptoProvider>,
    visto: Mutex<Vec<Vec<u8>>>,
}

impl ServerCertVerifier for Conferente {
    fn verify_server_cert(&self, dono: &CertificateDer<'_>, cadeia: &[CertificateDer<'_>], nome: &ServerName<'_>, ocsp: &[u8], agora: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        *self.visto.lock().unwrap() = std::iter::once(dono).chain(cadeia).map(|c| c.to_vec()).collect();
        match &self.dentro {
            Some(_) if self.fixos.iter().any(|f| f == dono.as_ref()) => {
                let parsed = rustls::server::ParsedCertificate::try_from(dono)?;
                rustls::client::verify_server_name(&parsed, nome)?;
                match x509::ficha(dono) {
                    Ok(f) if f.ate < agora.as_secs() as i64 => Err(rustls::CertificateError::Expired.into()),
                    _ => Ok(ServerCertVerified::assertion()),
                }
            }
            Some(d) => d.verify_server_cert(dono, cadeia, nome, ocsp, agora),
            None => Ok(ServerCertVerified::assertion()),
        }
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.provedor.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.provedor.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provedor.signature_verification_algorithms.supported_schemes()
    }
}

/// As autoridades do sistema mais as da Mozilla, porque o Windows só baixa as dele sob demanda.
static RAIZES: LazyLock<Arc<RootCertStore>> = LazyLock::new(|| {
    let mut r = RootCertStore::empty();
    r.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    r.add_parsable_certificates(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().cloned());
    Arc::new(r)
});

/// Carrega as autoridades antes do primeiro envio, que assim não espera por isso.
pub fn aquecer() {
    LazyLock::force(&RAIZES);
}

/// O que se sabe do TLS de uma conexão.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tls {
    pub versao: String,
    pub cifra: String,
    pub cadeia: Vec<Vec<u8>>,
    /// Dono do certificado de cliente que foi junto.
    pub cliente: Option<String>,
    pub conferido: bool,
    /// O servidor pediu um certificado de cliente.
    pub pede_cliente: bool,
}

/// Entrega o certificado de cliente e anota que o servidor pediu um.
#[derive(Debug)]
struct Apresenta {
    meu: Option<Arc<CertifiedKey>>,
    pediu: AtomicBool,
}

impl ResolvesClientCert for Apresenta {
    fn resolve(&self, _: &[&[u8]], _: &[rustls::SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        self.pediu.store(true, Ordering::Relaxed);
        self.meu.clone()
    }
    fn has_certs(&self) -> bool {
        true
    }
}

pub fn proteger(fio: Fio, host: &str, conferir: bool, certs: &Certificados, visto: &mut Tls) -> Result<Canal> {
    let provedor = provedor();
    let mut fixos = Vec::new();
    let dentro = conferir
        .then(|| -> Result<_> {
            let mut raizes = RAIZES.clone();
            if let Some(ca) = &certs.ca {
                let bytes = std::fs::read(ca).with_context(|| format!("Não consegui abrir o certificado da autoridade, {}", ca.display()))?;
                let id = x509::ler(&bytes, "").with_context(|| format!("No certificado da autoridade, {}", ca.display()))?;
                let r = Arc::make_mut(&mut raizes);
                r.add_parsable_certificates(id.cadeia.iter().cloned().map(CertificateDer::from));
                fixos = id.cadeia;
            }
            WebPkiServerVerifier::builder_with_provider(raizes, provedor.clone()).build().map_err(|e| anyhow!("{e}"))
        })
        .transpose()?;
    let conferente = Arc::new(Conferente { dentro, fixos, provedor: provedor.clone(), visto: Mutex::default() });
    let c = ClientConfig::builder_with_provider(provedor.clone()).with_safe_default_protocol_versions()?.dangerous().with_custom_certificate_verifier(conferente.clone());
    let meu = match certs.do_host(host) {
        None => None,
        Some(meu) => {
            let (cadeia, chave) = identidade(&meu.arquivo, &meu.senha).with_context(|| format!("No certificado de cliente de {}", meu.host))?;
            visto.cliente = x509::ficha(&cadeia[0]).ok().map(|f| f.nome().to_owned());
            let cadeia = cadeia.into_iter().map(CertificateDer::from).collect();
            Some(Arc::new(CertifiedKey::from_der(cadeia, chave, &provedor).map_err(|e| anyhow!("A chave do certificado de cliente não serve: {e}"))?))
        }
    };
    let apresenta = Arc::new(Apresenta { meu, pediu: AtomicBool::new(false) });
    let mut c = c.with_client_cert_resolver(apresenta.clone());
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    let nome = ServerName::try_from(host.trim_matches(['[', ']']).to_owned()).map_err(|_| anyhow!("{host} não serve como nome de servidor em https"))?;
    let mut t = StreamOwned::new(ClientConnection::new(Arc::new(c), nome)?, fio);
    let mut feito = Ok(());
    while t.conn.is_handshaking() {
        if let Err(e) = t.conn.complete_io(&mut t.sock) {
            feito = Err(e);
            break;
        }
    }
    visto.cadeia = std::mem::take(&mut conferente.visto.lock().unwrap());
    visto.conferido = conferir;
    visto.pede_cliente = apresenta.pediu.load(Ordering::Relaxed);
    feito?;
    visto.versao = match t.conn.protocol_version() {
        Some(rustls::ProtocolVersion::TLSv1_3) => "TLS 1.3".into(),
        Some(rustls::ProtocolVersion::TLSv1_2) => "TLS 1.2".into(),
        v => format!("{v:?}"),
    };
    visto.cifra = t.conn.negotiated_cipher_suite().and_then(|c| c.suite().as_str()).unwrap_or_default().trim_start_matches("TLS13_").trim_start_matches("TLS_").to_owned();
    Ok(Canal::Tls(Box::new(t)))
}

/// O ring não tem a troca de chaves resistente a computador quântico, e avisa. As outras bastam.
#[allow(deprecated)]
fn provedor() -> Arc<CryptoProvider> {
    Arc::new(cifras::default_provider())
}

fn identidade(arquivo: &Path, senha: &str) -> Result<(Vec<Vec<u8>>, PrivateKeyDer<'static>)> {
    let bytes = std::fs::read(arquivo).with_context(|| format!("Não consegui abrir {}", arquivo.display()))?;
    let id = x509::ler(&bytes, senha)?;
    ensure!(!id.cadeia.is_empty(), "o arquivo não tem certificado");
    let chave = match id.chave.context("o arquivo não tem a chave privada, e sem ela não dá para se identificar")? {
        x509::Chave::Pkcs8(k) => PrivateKeyDer::Pkcs8(k.into()),
        x509::Chave::Pkcs1(k) => PrivateKeyDer::Pkcs1(k.into()),
        x509::Chave::Sec1(k) => PrivateKeyDer::Sec1(k.into()),
    };
    Ok((id.cadeia, chave))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn quem_fica_fora_do_proxy() {
        let l = "localhost, .interno.br,10.0.0.1:8080,*.x.com";
        for (h, p, sim) in [("localhost", 80, true), ("a.interno.br", 443, true), ("interno.br", 1, true), ("10.0.0.1", 8080, true), ("10.0.0.1", 80, false), ("a.x.com", 80, true), ("ax.com", 80, false), ("google.com", 443, false)] {
            assert_eq!(fora_do_proxy(l, h, p), sim, "{h}:{p}");
        }
        assert!(fora_do_proxy("*", "a", 1));
        assert_eq!(Proxy::Fixo("p:3128".into()).para(true, "a.b", 443).as_deref(), Some("http://p:3128"));
        assert_eq!(Proxy::Nenhum.para(true, "a.b", 443), None);
    }
}
