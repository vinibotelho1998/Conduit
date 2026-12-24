//! O cliente HTTP. Fala HTTP/1.1, conta o tempo de cada fase e entrega a resposta enquanto chega.
use super::{
    cookies::Cookies,
    envio::Certificados,
    rede::{self, Canal, Demorou, Parado, Proxy, SemEndereco, Tls},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base::processo::Parar;
use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    time::{Duration, Instant},
};
use url::Url;

pub type Headers = Vec<(String, String)>;

pub const AGENTE: &str = concat!("Conduit/", env!("CARGO_PKG_VERSION"));
/// Redirecionamentos seguidos antes de desistir.
const SALTOS: usize = 20;
/// Resposta maior que isso para aqui, para não acabar com a memória.
const TETO: usize = 512 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Parte {
    Bytes(Vec<u8>),
    Arquivo(PathBuf),
}

#[derive(Clone, Debug, Default)]
pub struct Pedido {
    pub metodo: String,
    pub url: String,
    pub headers: Headers,
    pub corpo: Vec<Parte>,
    /// Sem resposta por este tempo, desiste. Nada quer dizer que espera.
    pub limite: Option<Duration>,
    pub conferir: bool,
    pub seguir: bool,
    pub certificados: Certificados,
    pub cookies: Cookies,
    pub proxy: Proxy,
    /// Headers de credencial, que não podem ir para outro servidor num redirecionamento.
    pub credenciais: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fase {
    #[default]
    Endereco,
    Conexao,
    Tls,
    Envio,
    Espera,
    Resposta,
}

impl Fase {
    pub fn nome(self) -> &'static str {
        match self {
            Self::Endereco => "Procurando o endereço",
            Self::Conexao => "Conectando",
            Self::Tls => "Combinando a segurança",
            Self::Envio => "Enviando",
            Self::Espera => "Esperando a resposta",
            Self::Resposta => "Recebendo",
        }
    }
}

/// Milissegundos em cada fase, com fração.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tempos {
    pub endereco: f64,
    pub conexao: f64,
    pub tls: f64,
    pub envio: f64,
    pub espera: f64,
    pub resposta: f64,
    pub total: f64,
}

/// Uma ida e volta. Um envio tem mais de uma quando o servidor redireciona.
#[derive(Clone, Debug, Default)]
pub struct Passo {
    pub metodo: String,
    pub url: String,
    pub ip: String,
    pub proxy: Option<String>,
    pub enviados: Headers,
    pub status: u16,
    pub motivo: String,
    pub headers: Headers,
    pub tls: Option<Tls>,
    pub tempos: Tempos,
}

#[derive(Clone, Debug, Default)]
pub struct Resposta {
    pub passos: Vec<Passo>,
    /// O corpo já descomprimido.
    pub corpo: Vec<u8>,
    /// Quanto o corpo ocupou na rede.
    pub trafegado: u64,
    pub total: f64,
    pub cookies: Cookies,
    /// Algo estranho que não impediu a leitura.
    pub aviso: Option<String>,
    /// O corpo parou de vir antes do fim, porque alguém cancelou ou porque a conexão caiu.
    pub pela_metade: bool,
}

impl Resposta {
    pub fn ultimo(&self) -> &Passo {
        self.passos.last().expect("toda resposta tem um passo")
    }
    pub fn header(&self, nome: &str) -> Option<&str> {
        header(&self.ultimo().headers, nome)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Falha {
    pub motivo: String,
    pub detalhe: String,
    pub parado: bool,
    pub passos: Vec<Passo>,
    pub total: f64,
    pub cookies: Cookies,
}

pub enum Evento<'a> {
    Fase(Fase),
    /// Quanto do corpo já foi, e quanto ele tem.
    Enviado(u64, u64),
    /// Chegaram o status e os headers da resposta que vale.
    Cabeca(&'a Passo),
    Dados(&'a [u8]),
}

pub fn header<'a>(h: &'a [(String, String)], nome: &str) -> Option<&'a str> {
    h.iter().find(|(k, _)| k.eq_ignore_ascii_case(nome)).map(|(_, v)| v.as_str())
}

fn sem(h: &mut Headers, nome: &str) {
    h.retain(|(k, _)| !k.eq_ignore_ascii_case(nome));
}

pub fn enviar(p: &Pedido, parar: &Parar, ver: &mut dyn FnMut(Evento)) -> Result<Box<Resposta>, Box<Falha>> {
    let comeco = Instant::now();
    let mut r = Resposta { cookies: p.cookies.clone(), ..Default::default() };
    let feito = percorrer(p, parar, ver, &mut r);
    r.total = ms(comeco);
    match feito {
        Ok(()) => Ok(Box::new(r)),
        Err(e) => {
            let parado = achar::<Parado>(&e).is_some() || parar.pedido();
            let ultimo = r.passos.last();
            let https = ultimo.is_some_and(|p| p.url.starts_with("https"));
            let pede = ultimo.and_then(|p| p.tls.as_ref()).is_some_and(|t| t.pede_cliente && t.cliente.is_none());
            let detalhe = detalhar(&e);
            Err(Box::new(Falha { motivo: if parado { "Envio cancelado".into() } else { explicar(&e, https, pede, &detalhe) }, detalhe, parado, passos: r.passos, total: r.total, cookies: r.cookies }))
        }
    }
}

fn ms(d: Instant) -> f64 {
    d.elapsed().as_secs_f64() * 1000.
}

/// Procura um erro de certo tipo em toda a corrente, também dentro dos erros de leitura.
fn achar<T: std::error::Error + Send + Sync + 'static>(e: &anyhow::Error) -> Option<&T> {
    e.downcast_ref::<T>().or_else(|| {
        e.chain().find_map(|c| c.downcast_ref::<T>().or_else(|| c.downcast_ref::<std::io::Error>().and_then(|e| e.get_ref()).and_then(|e| e.downcast_ref::<T>())))
    })
}

fn detalhar(e: &anyhow::Error) -> String {
    let mut v: Vec<String> = Vec::new();
    for c in e.chain() {
        let t = c.to_string();
        if !v.iter().any(|x| x.contains(&t)) {
            v.push(t);
        }
    }
    v.join(": ")
}

const PEDE_CLIENTE: &str = "O servidor pede um certificado de cliente, e nenhum foi junto. Cadastre em Certificados.";

/// O que dizer a quem está na tela, com o que dá para fazer.
fn explicar(e: &anyhow::Error, https: bool, pede: bool, detalhe: &str) -> String {
    use rustls::{AlertDescription as A, CertificateError as C, Error as T};
    if let Some(s) = achar::<SemEndereco>(e) {
        return format!("Não achei o endereço {}. Confira a url, a variável dela ou a VPN.", s.0);
    }
    if let Some(d) = achar::<Demorou>(e) {
        return format!("O servidor não respondeu em {} segundos. O limite fica em Ajustes do request.", d.0.as_secs_f32());
    }
    if let Some(t) = achar::<T>(e) {
        return match t {
            T::InvalidCertificate(c) => match c {
                C::Expired | C::ExpiredContext { .. } => "O certificado do servidor está vencido.".into(),
                C::NotValidYet | C::NotValidYetContext { .. } => "O certificado do servidor ainda não vale. Confira o relógio do computador.".into(),
                C::NotValidForName | C::NotValidForNameContext { .. } => "O certificado do servidor é de outro endereço.".into(),
                C::UnknownIssuer => "Não conheço quem assinou o certificado do servidor. Se a autoridade é interna, aponte o arquivo dela em Certificados.".into(),
                C::Other(o) if o.to_string().contains("CaUsedAsEndEntity") => "O certificado do servidor é assinado por ele mesmo. Para confiar nele, aponte o arquivo em Certificados.".into(),
                C::Revoked => "O certificado do servidor foi revogado.".into(),
                _ => "O certificado do servidor não passou na conferência.".into(),
            },
            T::AlertReceived(_) if pede => PEDE_CLIENTE.into(),
            T::AlertReceived(A::HandshakeFailure | A::ProtocolVersion | A::InsufficientSecurity) => "O servidor só aceita uma segurança antiga, que o Conduit não fala.".into(),
            T::PeerIncompatible(_) => "O servidor só aceita uma segurança antiga, que o Conduit não fala.".into(),
            T::AlertReceived(A::CertificateRequired | A::BadCertificate | A::UnknownCA | A::AccessDenied | A::CertificateUnknown | A::CertificateExpired) => "O servidor recusou o certificado de cliente que foi junto.".into(),
            T::AlertReceived(A::UnrecognisedName) => "O servidor não atende por este nome.".into(),
            T::InvalidMessage(_) => "Este endereço não fala https. Talvez a url deva começar com http.".into(),
            _ => "A conexão segura falhou.".into(),
        };
    }
    let tipo = e.chain().find_map(|c| c.downcast_ref::<std::io::Error>()).map(std::io::Error::kind);
    use std::io::ErrorKind as K;
    match tipo {
        Some(K::ConnectionRefused) => "Nada responde neste endereço e porta. O serviço está de pé?".into(),
        Some(K::HostUnreachable | K::NetworkUnreachable) => "Não há caminho até o servidor. Confira a rede ou a VPN.".into(),
        Some(K::TimedOut) => "O servidor não atendeu a conexão a tempo. Confira o endereço, a porta e a VPN.".into(),
        Some(K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe) if https && pede => PEDE_CLIENTE.into(),
        Some(K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe) => "O servidor fechou a conexão antes de responder.".into(),
        _ => {
            let mut c = detalhe.chars();
            c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

fn percorrer(p: &Pedido, parar: &Parar, ver: &mut dyn FnMut(Evento), r: &mut Resposta) -> Result<()> {
    let mut url = Url::parse(&p.url).with_context(|| format!("A url {} não é válida", p.url))?;
    let mut metodo = p.metodo.clone();
    let mut headers = p.headers.clone();
    let mut corpo = &p.corpo[..];
    loop {
        ensure!(matches!(url.scheme(), "http" | "https"), "A url precisa começar com http ou https");
        let ultimo = !p.seguir || r.passos.len() >= SALTOS;
        r.passos.push(Passo { metodo: metodo.clone(), url: url.to_string(), ..Default::default() });
        let mut seguinte = None;
        uma_vez(p, &url, &metodo, &headers, corpo, parar, ver, r, &mut |passo| {
            let para = header(&passo.headers, "location").filter(|_| matches!(passo.status, 301 | 302 | 303 | 307 | 308))?;
            seguinte = url.join(para).ok().filter(|_| !ultimo);
            seguinte.as_ref().map(|_| ())
        })?;
        let Some(nova) = seguinte else {
            if ultimo && p.seguir && matches!(r.ultimo().status, 301 | 302 | 303 | 307 | 308) {
                r.aviso = Some(format!("Parei depois de {SALTOS} redirecionamentos."));
            }
            return Ok(());
        };
        let s = r.ultimo().status;
        if (s == 303 && metodo != "HEAD") || (s == 302 && metodo != "HEAD") || (s == 301 && metodo == "POST") {
            if metodo != "GET" {
                for h in ["Content-Length", "Content-Type", "Content-Encoding", "Transfer-Encoding"] {
                    sem(&mut headers, h);
                }
            }
            metodo = "GET".into();
            corpo = &[];
        }
        let mesma = nova.host_str() == url.host_str() && (nova.origin() == url.origin() || (url.scheme(), nova.scheme(), url.port(), nova.port()) == ("http", "https", None, None));
        if !mesma {
            for h in p.credenciais.iter().map(String::as_str).chain(["Authorization", "Cookie"]) {
                sem(&mut headers, h);
            }
        }
        sem(&mut headers, "Host");
        let ancora = url.fragment().map(str::to_owned);
        url = nova;
        if url.fragment().is_none() {
            url.set_fragment(ancora.as_deref());
        }
    }
}

/// Um pedido e a resposta dele. `desvia` diz se a resposta é só um redirecionamento a seguir, e
/// nesse caso o corpo não interessa.
#[allow(clippy::too_many_arguments)]
fn uma_vez(p: &Pedido, url: &Url, metodo: &str, headers: &Headers, corpo: &[Parte], parar: &Parar, ver: &mut dyn FnMut(Evento), r: &mut Resposta, desvia: &mut dyn FnMut(&Passo) -> Option<()>) -> Result<()> {
    let https = url.scheme() == "https";
    let host = url.host_str().context("A url não tem o endereço do servidor")?;
    let porta = url.port_or_known_default().context("A url não tem porta")?;
    let proxy = p.proxy.para(https, host, porta).map(|t| Url::parse(&t).with_context(|| format!("O proxy {t} não é um endereço válido"))).transpose()?;
    let tunel = https || proxy.as_ref().is_some_and(|p| p.scheme().starts_with("socks"));

    let comeco = Instant::now();
    macro_rules! passo {
        () => {
            r.passos.last_mut().unwrap()
        };
    }
    // O passo guarda o tempo mesmo quando a fase falha no meio.
    macro_rules! fase {
        ($campo:ident, $fase:expr, $faz:expr) => {{
            ver(Evento::Fase($fase));
            let t = Instant::now();
            let feito = $faz;
            let q = passo!();
            q.tempos.$campo = ms(t);
            q.tempos.total = ms(comeco);
            feito?
        }};
    }

    let alvo = match &proxy {
        Some(x) => {
            passo!().proxy = Some(format!("{}:{}", x.host_str().unwrap_or_default(), x.port().unwrap_or(if x.scheme().starts_with("socks") { 1080 } else { 80 })));
            (x.host_str().context("O proxy não tem endereço")?, x.port().unwrap_or(if x.scheme().starts_with("socks") { 1080 } else { 80 }))
        }
        None => (host, porta),
    };
    let enderecos = fase!(endereco, Fase::Endereco, rede::endereco(alvo.0, alvo.1, parar));
    let mut fio = fase!(conexao, Fase::Conexao, (|| {
        let (mut fio, ip) = rede::ligar(&enderecos, parar, p.limite).with_context(|| format!("sem conexão com {}:{}", alvo.0, alvo.1))?;
        passo!().ip = ip.to_string();
        if let Some(x) = proxy.as_ref().filter(|_| tunel) {
            rede::atravessar(&mut fio, x, host, porta)?;
        }
        anyhow::Ok(Some(fio))
    })());
    let mut canal = if https {
        fase!(tls, Fase::Tls, {
            let mut visto = Tls::default();
            let c = rede::proteger(fio.take().unwrap(), host, p.conferir, &p.certificados, &mut visto);
            passo!().tls = Some(visto);
            c
        })
    } else {
        Canal::Claro(fio.take().unwrap())
    };

    // ---- envio
    let tamanhos: Vec<u64> = corpo
        .iter()
        .map(|c| match c {
            Parte::Bytes(b) => Ok(b.len() as u64),
            Parte::Arquivo(a) => std::fs::metadata(a).map(|m| m.len()).with_context(|| format!("Não consegui abrir {}", a.display())),
        })
        .collect::<Result<_>>()?;
    let total: u64 = tamanhos.iter().sum();
    let mut h: Headers = Vec::new();
    let mut por = |nome: &str, valor: String| {
        if header(headers, nome).is_none() {
            h.push((nome.into(), valor));
        }
    };
    por("Host", if url.port().is_some() { format!("{host}:{porta}") } else { host.into() });
    por("Accept", "*/*".into());
    por("Accept-Encoding", "gzip, deflate, br".into());
    por("Connection", "keep-alive".into());
    por("User-Agent", AGENTE.into());
    if let Some(c) = rede::credencial(url) {
        por("Authorization", format!("Basic {c}"));
    }
    if !tunel && let Some(c) = proxy.as_ref().and_then(rede::credencial) {
        por("Proxy-Authorization", format!("Basic {c}"));
    }
    let pedacos = header(headers, "transfer-encoding").is_some_and(|v| v.to_lowercase().contains("chunked"));
    if !pedacos && (total > 0 || matches!(metodo, "POST" | "PUT" | "PATCH")) {
        por("Content-Length", total.to_string());
    }
    let guardados = r.cookies.para(host.trim_matches(['[', ']']));
    if !guardados.is_empty() && header(headers, "cookie").is_none() {
        por("Cookie", guardados.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "));
    }
    // Host primeiro, como todo mundo manda, e os da pessoa na ordem em que ela pôs.
    h.extend(headers.iter().cloned());
    h.sort_by_key(|(k, _)| !k.eq_ignore_ascii_case("host"));
    for (k, v) in &h {
        ensure!(!k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic() && b != b':'), "O header {k:?} tem um caractere que não pode");
        ensure!(!v.contains(['\r', '\n', '\0']), "O header {k} tem quebra de linha no valor");
    }
    ensure!(!metodo.is_empty() && metodo.bytes().all(|b| b.is_ascii_graphic()), "O método {metodo:?} não é válido");
    let caminho = {
        let q = url.query().map(|q| format!("?{q}")).unwrap_or_default();
        if proxy.is_some() && !tunel { format!("http://{host}{}{}{q}", url.port().map(|p| format!(":{p}")).unwrap_or_default(), url.path()) } else { format!("{}{q}", url.path()) }
    };
    let mut cabeca = format!("{metodo} {caminho} HTTP/1.1\r\n");
    for (k, v) in &h {
        cabeca.push_str(&format!("{k}: {}\r\n", v.trim()));
    }
    cabeca.push_str("\r\n");
    passo!().enviados = h;

    ver(Evento::Fase(Fase::Envio));
    let t = Instant::now();
    let mandado = mandar(&mut canal, cabeca.as_bytes(), corpo, total, pedacos, ver);
    passo!().tempos.envio = ms(t);
    // Quem recusa um corpo grande responde e fecha no meio do envio. A resposta é que explica.
    let mandado = match mandado {
        Err(e) if achar::<Parado>(&e).is_some() || achar::<Demorou>(&e).is_some() || e.downcast_ref::<std::io::Error>().is_none() => return Err(e),
        m => m,
    };

    // ---- resposta
    let mut leitor = Leitor { canal, sobra: Vec::new(), lidos: 0 };
    let lida = fase!(espera, Fase::Espera, leitor.cabeca().map_err(|e| mandado.err().unwrap_or(e)));
    let q = passo!();
    (q.status, q.motivo, q.headers) = lida;
    for (k, v) in &q.headers {
        if k.eq_ignore_ascii_case("set-cookie") {
            r.cookies.receber(host.trim_matches(['[', ']']), v);
        }
    }
    if desvia(q).is_some() {
        return Ok(());
    }
    let q = q.clone();
    ver(Evento::Cabeca(&q));
    ver(Evento::Fase(Fase::Resposta));
    let t = Instant::now();
    leitor.lidos = 0;
    let mut saida = Descompressor::novo(header(&q.headers, "content-encoding").unwrap_or_default());
    let mut feito = Ok(());
    if metodo != "HEAD" && !matches!(q.status, 204 | 304 | 100..=199) {
        feito = leitor.corpo(&q.headers, &mut |b| {
            let novo = saida.por(b);
            if !novo.is_empty() {
                r.corpo.extend_from_slice(&novo);
                ver(Evento::Dados(&novo));
            }
            r.corpo.len() < TETO
        });
        let resto = saida.fim();
        if !resto.is_empty() {
            r.corpo.extend_from_slice(&resto);
            ver(Evento::Dados(&resto));
        }
    }
    r.trafegado = leitor.lidos;
    let f = passo!();
    f.tempos.resposta = ms(t);
    f.tempos.total = ms(comeco);
    if r.corpo.len() >= TETO {
        r.aviso = Some("A resposta passou de 512 MB e parei de guardar.".into());
    } else if let Err(e) = feito {
        // Resposta cortada ainda vale: mostra o que veio e diz que faltou. Num fluxo que não acaba,
        // cancelar é o jeito normal de terminar.
        if r.corpo.is_empty() {
            return Err(e);
        }
        r.pela_metade = true;
        r.aviso = Some(if achar::<Parado>(&e).is_some() || parar.pedido() { "Você cancelou antes do fim. Isto é o que tinha chegado.".into() } else if achar::<Demorou>(&e).is_some() { "A resposta parou de chegar antes do fim.".into() } else { "O servidor fechou a conexão antes do fim da resposta.".into() });
    } else if saida.estragado {
        r.aviso = Some("O servidor disse que comprimiu a resposta, mas ela não abre. Está como veio.".into());
    }
    Ok(())
}

fn mandar(canal: &mut Canal, cabeca: &[u8], corpo: &[Parte], total: u64, pedacos: bool, ver: &mut dyn FnMut(Evento)) -> Result<()> {
    // Um corpo pequeno vai junto com a cabeça, num pacote só.
    if let ([Parte::Bytes(b)], false) = (corpo, pedacos)
        && b.len() < 16 << 10
    {
        canal.write_all(&[cabeca, b].concat())?;
        canal.flush()?;
        return Ok(());
    }
    canal.write_all(cabeca)?;
    let mut foram = 0;
    let mut mandar = |b: &[u8]| -> Result<()> {
        if pedacos {
            write!(canal, "{:x}\r\n", b.len())?;
        }
        canal.write_all(b)?;
        if pedacos {
            canal.write_all(b"\r\n")?;
        }
        canal.flush()?;
        foram += b.len() as u64;
        ver(Evento::Enviado(foram, total));
        Ok(())
    };
    for p in corpo {
        match p {
            Parte::Bytes(b) => b.chunks(64 << 10).try_for_each(&mut mandar)?,
            Parte::Arquivo(a) => {
                let mut f = File::open(a).map_err(|e| anyhow!("Não consegui abrir {}: {e}", a.display()))?;
                let mut b = vec![0; 64 << 10];
                loop {
                    let n = f.read(&mut b).map_err(|e| anyhow!("Não consegui ler {}: {e}", a.display()))?;
                    if n == 0 {
                        break;
                    }
                    mandar(&b[..n])?;
                }
            }
        }
    }
    if pedacos {
        canal.write_all(b"0\r\n\r\n")?;
    }
    canal.flush()?;
    Ok(())
}

struct Leitor {
    canal: Canal,
    sobra: Vec<u8>,
    lidos: u64,
}

impl Leitor {
    /// Lê mais um tanto. Zero quer dizer que o servidor fechou.
    fn mais(&mut self) -> Result<usize> {
        let mut b = [0; 32 << 10];
        let n = match self.canal.read(&mut b) {
            // Muito servidor fecha o TLS sem se despedir.
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => 0,
            r => r?,
        };
        self.sobra.extend_from_slice(&b[..n]);
        Ok(n)
    }

    fn cabeca(&mut self) -> Result<(u16, String, Headers)> {
        loop {
            let mut v = vec![httparse::EMPTY_HEADER; 512];
            let mut r = httparse::Response::new(&mut v);
            let lido = httparse::ParserConfig::default()
                .allow_spaces_after_header_name_in_responses(true)
                .allow_obsolete_multiline_headers_in_responses(true)
                .allow_multiple_spaces_in_response_status_delimiters(true)
                .ignore_invalid_headers_in_responses(true)
                .parse_response(&mut r, &self.sobra)
                .map_err(|e| anyhow!("A resposta não é HTTP: {e}"))?;
            if let httparse::Status::Complete(n) = lido {
                let texto = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap_or_else(|_| b.iter().map(|b| *b as char).collect());
                let codigo = r.code.unwrap_or(0);
                let pronta = (codigo, r.reason.unwrap_or_default().to_owned(), r.headers.iter().map(|h| (h.name.to_owned(), texto(h.value))).collect());
                self.sobra.drain(..n);
                // 100 e 103 são avisos antes da resposta de verdade.
                if (100..200).contains(&codigo) && codigo != 101 {
                    continue;
                }
                return Ok(pronta);
            }
            ensure!(self.sobra.len() < 1 << 20, "Os headers da resposta passam de 1 MB");
            if self.mais()? == 0 {
                bail!(anyhow!(std::io::Error::from(std::io::ErrorKind::ConnectionReset)).context(if self.sobra.is_empty() { "o servidor fechou sem responder" } else { "o servidor fechou no meio dos headers" }));
            }
        }
    }

    /// Entrega o corpo aos pedaços, enquanto `f` quiser mais.
    fn corpo(&mut self, h: &Headers, f: &mut dyn FnMut(&[u8]) -> bool) -> Result<()> {
        if h.iter().any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.to_lowercase().contains("chunked")) {
            return self.corpo_em_pedacos(f);
        }
        let mut falta = header(h, "content-length").and_then(|v| v.split(',').next()?.trim().parse::<u64>().ok());
        loop {
            if !self.sobra.is_empty() {
                let n = falta.map_or(self.sobra.len(), |x| self.sobra.len().min(x.min(usize::MAX as u64) as usize));
                self.lidos += n as u64;
                let continuar = f(&self.sobra[..n]);
                self.sobra.clear();
                if let Some(x) = &mut falta {
                    *x -= n as u64;
                }
                if !continuar {
                    return Ok(());
                }
            }
            if falta == Some(0) {
                return Ok(());
            }
            if self.mais()? == 0 {
                ensure!(falta.is_none(), "o servidor fechou a conexão, faltaram {} bytes", falta.unwrap_or(0));
                return Ok(());
            }
        }
    }

    fn corpo_em_pedacos(&mut self, f: &mut dyn FnMut(&[u8]) -> bool) -> Result<()> {
        loop {
            let linha = self.linha()?;
            let n = usize::from_str_radix(linha.split(';').next().unwrap_or_default().trim(), 16).map_err(|_| anyhow!("pedaço da resposta com tamanho inválido, {linha:?}"))?;
            if n == 0 {
                // Os headers do fim não interessam a ninguém.
                while !self.linha().unwrap_or_default().is_empty() {}
                return Ok(());
            }
            let mut falta = n;
            while falta > 0 {
                if self.sobra.is_empty() {
                    ensure!(self.mais()? > 0, "o servidor fechou a conexão no meio da resposta");
                }
                let k = self.sobra.len().min(falta);
                self.lidos += k as u64;
                let continuar = f(&self.sobra[..k]);
                self.sobra.drain(..k);
                falta -= k;
                if !continuar {
                    return Ok(());
                }
            }
            ensure!(self.linha()?.is_empty(), "pedaço da resposta maior do que dizia");
        }
    }

    fn linha(&mut self) -> Result<String> {
        loop {
            if let Some(i) = self.sobra.iter().position(|b| *b == b'\n') {
                let l: Vec<u8> = self.sobra.drain(..=i).collect();
                return Ok(String::from_utf8_lossy(&l).trim_end_matches(['\r', '\n']).to_owned());
            }
            ensure!(self.sobra.len() < 1 << 16, "linha longa demais na resposta");
            ensure!(self.mais()? > 0, "o servidor fechou a conexão no meio da resposta");
        }
    }
}

/// Descomprime enquanto chega, na ordem contrária em que foi comprimido.
struct Descompressor {
    camadas: Vec<Camada>,
    cru: Vec<u8>,
    saiu: bool,
    estragado: bool,
}

enum Camada {
    Gzip(flate2::write::MultiGzDecoder<Vec<u8>>),
    Zlib(flate2::write::ZlibDecoder<Vec<u8>>),
    Deflate(flate2::write::DeflateDecoder<Vec<u8>>),
    /// Ainda não se sabe se o deflate veio com a capa do zlib.
    Duvida,
    Brotli(Box<brotli_decompressor::DecompressorWriter<Vec<u8>>>),
}

impl Camada {
    fn por(&mut self, b: &[u8]) -> std::io::Result<Vec<u8>> {
        if let (Self::Duvida, Some(c)) = (&self, b.first()) {
            *self = if c & 0xf == 8 && c >> 4 <= 7 { Self::Zlib(flate2::write::ZlibDecoder::new(Vec::new())) } else { Self::Deflate(flate2::write::DeflateDecoder::new(Vec::new())) };
        }
        macro_rules! passar {
            ($d:expr) => {{
                $d.write_all(b)?;
                $d.flush()?;
                Ok(std::mem::take($d.get_mut()))
            }};
        }
        match self {
            Self::Gzip(d) => passar!(d),
            Self::Zlib(d) => passar!(d),
            Self::Deflate(d) => passar!(d),
            Self::Duvida => Ok(Vec::new()),
            Self::Brotli(d) => {
                d.write_all(b)?;
                Ok(std::mem::take(d.get_mut()))
            }
        }
    }
}

impl Descompressor {
    fn novo(tipos: &str) -> Self {
        let camadas = tipos
            .split(',')
            .rev()
            .filter_map(|t| match t.trim().to_lowercase().as_str() {
                "gzip" | "x-gzip" => Some(Camada::Gzip(flate2::write::MultiGzDecoder::new(Vec::new()))),
                "deflate" => Some(Camada::Duvida),
                "br" => Some(Camada::Brotli(Box::new(brotli_decompressor::DecompressorWriter::new(Vec::new(), 32 << 10)))),
                _ => None,
            })
            .collect();
        Self { camadas, cru: Vec::new(), saiu: false, estragado: false }
    }

    fn por(&mut self, b: &[u8]) -> Vec<u8> {
        if self.camadas.is_empty() || self.estragado {
            return b.to_vec();
        }
        if !self.saiu {
            // Guarda o começo, para devolver como veio se nada abrir.
            self.cru.extend_from_slice(b);
        }
        let mut v = b.to_vec();
        for c in &mut self.camadas {
            match c.por(&v) {
                Ok(n) => v = n,
                Err(_) => {
                    self.estragado = true;
                    return if self.saiu { Vec::new() } else { std::mem::take(&mut self.cru) };
                }
            }
        }
        if !v.is_empty() {
            self.saiu = true;
            self.cru = Vec::new();
        }
        v
    }

    fn fim(&mut self) -> Vec<u8> {
        if !self.camadas.is_empty() && !self.saiu && !self.estragado && !self.cru.is_empty() {
            self.estragado = !matches!(self.cru.len(), 0..=20);
            return if self.estragado { std::mem::take(&mut self.cru) } else { Vec::new() };
        }
        Vec::new()
    }
}

/// O corpo como texto, pelo charset que o servidor disse ou pelo que parecer.
pub fn texto(corpo: &[u8], tipo: &str) -> String {
    let charset = tipo.split(';').skip(1).find_map(|p| p.trim().to_lowercase().strip_prefix("charset=").map(|c| c.trim_matches(['"', '\'', ' ']).to_owned())).unwrap_or_default();
    let utf16 = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match corpo {
        [0xef, 0xbb, 0xbf, r @ ..] => return String::from_utf8_lossy(r).into_owned(),
        [0xff, 0xfe, r @ ..] => return utf16(r, u16::from_le_bytes),
        [0xfe, 0xff, r @ ..] => return utf16(r, u16::from_be_bytes),
        _ => {}
    }
    match charset.as_str() {
        "utf-16le" => return utf16(corpo, u16::from_le_bytes),
        "utf-16" | "utf-16be" => return utf16(corpo, u16::from_be_bytes),
        "iso-8859-1" | "latin1" | "latin-1" | "windows-1252" | "cp1252" | "iso-8859-15" | "us-ascii" => {}
        "utf-8" | "utf8" => return String::from_utf8_lossy(corpo).into_owned(),
        _ => {
            if let Ok(t) = std::str::from_utf8(corpo) {
                return t.to_owned();
            }
        }
    }
    const ALTOS: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    corpo.iter().map(|b| if (0x80..0xa0).contains(b) { ALTOS[*b as usize - 0x80] } else { *b as char }).collect()
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    /// Atende uma conexão por roteiro, guarda o que recebeu e responde os pedaços com pausa entre
    /// eles.
    fn servidor(roteiros: Vec<Vec<Vec<u8>>>) -> (String, Arc<Mutex<Vec<String>>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let vistos = Arc::new(Mutex::new(Vec::new()));
        let v = vistos.clone();
        std::thread::spawn(move || {
            for r in roteiros {
                let (mut s, _) = l.accept().unwrap();
                v.lock().unwrap().push(ler_pedido(&mut s));
                for p in r {
                    let _ = s.write_all(&p);
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
        });
        (url, vistos)
    }

    fn ler_pedido(s: &mut TcpStream) -> String {
        let mut v = Vec::new();
        let mut b = [0; 65536];
        loop {
            let t = String::from_utf8_lossy(&v).into_owned();
            if let Some(i) = t.find("\r\n\r\n") {
                let n: usize = t.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(|n| n.parse().unwrap())).unwrap_or(0);
                if v.len() >= i + 4 + n && !(t.contains("chunked") && !t.ends_with("0\r\n\r\n")) {
                    return t;
                }
            }
            let n = s.read(&mut b).unwrap();
            assert!(n > 0, "o cliente fechou: {t}");
            v.extend_from_slice(&b[..n]);
        }
    }

    fn pedido(url: &str) -> Pedido {
        Pedido { metodo: "GET".into(), url: url.into(), conferir: true, seguir: true, proxy: Proxy::Nenhum, ..Default::default() }
    }

    fn ir(p: &Pedido) -> Resposta {
        *enviar(p, &Parar::default(), &mut |_| {}).map_err(|e| format!("{e:?}")).unwrap()
    }

    fn uma(resposta: Vec<Vec<u8>>) -> Resposta {
        ir(&pedido(&servidor(vec![resposta]).0))
    }

    #[test]
    fn formas_de_corpo() {
        let r = uma(vec![b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 Tudo certo\r\nContent-Len".to_vec(), b"gth: 5\r\nX: \xe7\r\n\r\nol".to_vec(), b"a !lixo depois".to_vec()]);
        assert_eq!((r.ultimo().status, r.ultimo().motivo.as_str(), &r.corpo[..], r.header("x"), r.trafegado), (200, "Tudo certo", &b"ola !"[..], Some("\u{e7}"), 5));
        let r = uma(vec![b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r".to_vec(), b"\nA;x=1\r\n0123456".to_vec(), b"789\r\n0\r\nFim: 1\r\n\r\n".to_vec()]);
        assert_eq!(r.corpo, b"abcd0123456789");
        let r = uma(vec![b"HTTP/1.0 200\r\n\r\nate fechar".to_vec()]);
        assert_eq!((r.corpo, r.aviso), (b"ate fechar".to_vec(), None));
        let r = uma(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\npouco".to_vec()]);
        assert_eq!(r.corpo, b"pouco");
        assert!(r.aviso.unwrap().contains("antes do fim"));
        let r = uma(vec![b"HTTP/1.1 204 No Content\r\nContent-Length: 9\r\n\r\n".to_vec()]);
        assert!(r.corpo.is_empty() && r.aviso.is_none());
    }

    #[test]
    fn descomprime_enquanto_chega() {
        use flate2::{Compression, write::*};
        let claro: Vec<u8> = (0..20000u32).flat_map(|n| n.to_string().into_bytes()).collect();
        let faz = |tipo: &str| -> Vec<u8> {
            macro_rules! c {
                ($e:ident) => {{
                    let mut e = $e::new(Vec::new(), Compression::default());
                    e.write_all(&claro).unwrap();
                    e.finish().unwrap()
                }};
            }
            match tipo {
                "gzip" => c!(GzEncoder),
                "zlib" => c!(ZlibEncoder),
                _ => c!(DeflateEncoder),
            }
        };
        for (tipo, corpo) in [("gzip", faz("gzip")), ("deflate", faz("zlib")), ("deflate", faz("cru"))] {
            let mut v = vec![format!("HTTP/1.1 200 OK\r\nContent-Encoding: {tipo}\r\nContent-Length: {}\r\n\r\n", corpo.len()).into_bytes()];
            v.extend(corpo.chunks(7000).map(<[u8]>::to_vec));
            let r = uma(v);
            assert!(r.corpo == claro && r.aviso.is_none() && r.trafegado < 60000, "{tipo}: {} {:?}", r.corpo.len(), r.aviso);
        }
        // Diz que é gzip e não é: mostra como veio.
        let r = uma(vec![b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\n{\"a\": \"nao comprimido de verdade\"}".to_vec()]);
        assert!(r.corpo.starts_with(b"{\"a\"") && r.aviso.is_some(), "{:?}", String::from_utf8_lossy(&r.corpo));
        // Brotli escrito pelo Node.
        let br = [0x1bu8, 0xcb, 0x00, 0xf8, 0x2d, 0x0a, 0xec, 0x86, 0x33, 0x21, 0x12, 0xb1, 0x2f, 0x42, 0x43, 0x7d, 0xa7, 0x3f, 0x4e, 0x73, 0x6a, 0xb6, 0xbd, 0xd0, 0x61, 0x8c, 0x01, 0x47, 0x1e, 0xd8, 0x6f, 0x78, 0xb3, 0xe8, 0x74, 0xb9, 0x4d, 0x85, 0xb7, 0xbe, 0x00, 0xa9, 0x81, 0x24, 0xac, 0x18, 0x94, 0x81, 0xe2, 0x24, 0x1e, 0x12, 0xd7, 0xa3, 0xb6, 0x01];
        let r = uma(vec![format!("HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: {}\r\n\r\n", br.len()).into_bytes(), br[..20].to_vec(), br[20..].to_vec()]);
        assert!(r.aviso.is_none() && r.corpo == "{\"olá\": \"mundo\", \"n\": [1, 2, 3]}\n".repeat(6).into_bytes(), "{:?} {:?}", r.aviso, String::from_utf8_lossy(&r.corpo));
    }

    #[test]
    fn redireciona_sem_vazar_credencial() {
        let (b, vb) = servidor(vec![vec![b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()]]);
        let b = b.replace("127.0.0.1", "localhost");
        let (a, va) = servidor(vec![
            vec![b"HTTP/1.1 302 Found\r\nSet-Cookie: s=1\r\nLocation: /dois\r\n\r\n".to_vec()],
            vec![format!("HTTP/1.1 307 Outro\r\nLocation: {b}/tres#x\r\n\r\n").into_bytes()],
        ]);
        let mut p = pedido(&format!("{a}/um?q=1"));
        p.metodo = "POST".into();
        p.corpo = vec![Parte::Bytes(b"corpo".to_vec())];
        p.headers = vec![("Authorization".into(), "Bearer x".into()), ("X-Api-Key".into(), "k".into()), ("Content-Type".into(), "text/plain".into()), ("X-Outro".into(), "fica".into())];
        p.credenciais = vec!["X-Api-Key".into()];
        let r = ir(&p);
        assert_eq!(r.passos.iter().map(|p| (p.metodo.as_str(), p.status)).collect::<Vec<_>>(), [("POST", 302), ("GET", 307), ("GET", 200)]);
        let (va, vb) = (va.lock().unwrap(), vb.lock().unwrap());
        assert!(va[0].starts_with("POST /um?q=1 HTTP/1.1\r\nHost: 127.0.0.1:") && va[0].ends_with("\r\n\r\ncorpo"));
        assert!(va[1].contains("Cookie: s=1") && va[1].contains("Bearer x") && !va[1].contains("Content-Type"), "{}", va[1]);
        assert!(!vb[0].contains("Bearer") && !vb[0].contains("X-Api-Key") && !vb[0].contains("Cookie") && vb[0].contains("X-Outro: fica"), "{}", vb[0]);
        assert_eq!(r.cookies.para("127.0.0.1")["s"], "1");
        p.seguir = false;
        p.url = servidor(vec![vec![b"HTTP/1.1 302 Found\r\nLocation: /x\r\nContent-Length: 1\r\n\r\nz".to_vec()]]).0;
        let r = ir(&p);
        assert_eq!((r.ultimo().status, &r.corpo[..]), (302, &b"z"[..]));
    }

    #[test]
    fn para_na_hora_e_respeita_o_limite() {
        let calado = || servidor(vec![vec![b"HTTP/1.1 200 OK\r\n\r\ndata: 1\n\n".to_vec(), Vec::new()].into_iter().chain((0..200).map(|_| Vec::new())).collect()]).0;
        let parar = Parar::default();
        let mut veio = Vec::new();
        let t = Instant::now();
        let outro = parar.clone();
        let r = enviar(&pedido(&calado()), &parar, &mut |e| {
            if let Evento::Dados(b) = e {
                veio.extend_from_slice(b);
                outro.agora();
            }
        })
        .unwrap();
        // O que tinha chegado fica, com o aviso de que não é tudo.
        assert!(r.pela_metade && r.aviso.as_ref().is_some_and(|a| a.contains("cancelou")) && veio == b"data: 1\n\n" && r.corpo == veio && t.elapsed() < Duration::from_millis(900), "{r:?} {:?}", t.elapsed());
        // Antes de chegar algo, cancelar é só cancelar.
        let parar = Parar::default();
        let outro = parar.clone();
        let e = enviar(&pedido(&servidor(vec![vec![b"HTTP/1.1 200 OK\r\n\r\n".to_vec()].into_iter().chain((0..200).map(|_| Vec::new())).collect()]).0), &parar, &mut |e| {
            if matches!(e, Evento::Cabeca(_)) {
                outro.agora();
            }
        })
        .unwrap_err();
        assert!(e.parado);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = Pedido { limite: Some(Duration::from_millis(200)), ..pedido(&format!("http://{}", l.local_addr().unwrap())) };
        let e = enviar(&p, &Parar::default(), &mut |_| {}).unwrap_err();
        assert!(e.motivo.contains("não respondeu em 0.2"), "{e:?}");
    }

    #[test]
    fn erros_que_dizem_o_que_fazer() {
        let falha = |u: &str| enviar(&pedido(u), &Parar::default(), &mut |_| {}).unwrap_err().motivo;
        assert!(falha("http://127.0.0.1:1/").contains("Nada responde"), "{}", falha("http://127.0.0.1:1/"));
        assert!(falha("http://nao-existe.invalid/").contains("Não achei o endereço nao-existe.invalid"));
        assert!(falha("ftp://a/").contains("começar com http"));
        assert!(falha(&servidor(vec![vec![b"SSH-2.0-OpenSSH\r\n".to_vec()]]).0).contains("não é HTTP"));
        assert!(falha(&servidor(vec![vec![]]).0).contains("fechou a conexão"));
        let p = Pedido { headers: vec![("A".into(), "x\r\nB: y".into())], ..pedido(&servidor(vec![vec![]]).0) };
        assert!(enviar(&p, &Parar::default(), &mut |_| {}).unwrap_err().motivo.contains("quebra de linha"));
    }

    #[test]
    fn manda_arquivo_e_em_pedacos() {
        let a = std::env::temp_dir().join(format!("conduit-http-{}", std::process::id()));
        std::fs::write(&a, vec![b'z'; 100_000]).unwrap();
        let ok = || vec![b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec()];
        let (u, v) = servidor(vec![ok(), ok()]);
        let mut p = Pedido { metodo: "PUT".into(), corpo: vec![Parte::Bytes(b"<".to_vec()), Parte::Arquivo(a.clone()), Parte::Bytes(b">".to_vec())], ..pedido(&u) };
        let mut foi = (0, 0);
        enviar(&p, &Parar::default(), &mut |e| if let Evento::Enviado(a, b) = e { foi = (a, b) }).unwrap();
        assert_eq!(foi, (100_002, 100_002));
        p.headers = vec![("Transfer-Encoding".into(), "chunked".into())];
        ir(&p);
        let v = v.lock().unwrap();
        assert!(v[0].contains("Content-Length: 100002") && v[0].ends_with("zz>"));
        assert!(!v[1].contains("Content-Length") && v[1].ends_with("1\r\n>\r\n0\r\n\r\n"), "{}", &v[1][v[1].len() - 60..]);
        std::fs::remove_file(a).unwrap();
    }

    #[test]
    fn letras_da_resposta() {
        assert_eq!(texto("ação".as_bytes(), "text/html"), "ação");
        assert_eq!(texto(b"a\xe7\xe3o", "text/html"), "ação");
        assert_eq!(texto(b"\x93oi\x94", "text/plain; charset=ISO-8859-1"), "“oi”");
        assert_eq!(texto(&[0xff, 0xfe, b'a', 0], ""), "a");
        assert_eq!(texto(&[0xef, 0xbb, 0xbf, b'{'], "application/json"), "{");
    }
}
