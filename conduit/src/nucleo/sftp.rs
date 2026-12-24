//! Arquivos num servidor, por SFTP. A ligação é do `ssh` do sistema, que já conhece chaves, agente,
//! `~/.ssh/config` e saltos entre servidores. Aqui fica o protocolo de arquivos que corre por cima, e
//! várias operações podem andar ao mesmo tempo na mesma conexão.
use super::yaml::{Mapa, texto_de};
use anyhow::{Context, Result, bail, ensure};
use base::{
    processo::Parar,
    sistema::{Grupo, achar, comando, proteger},
};
use std::{
    collections::{HashMap, VecDeque},
    fmt,
    fs::{self, File},
    io::{BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

/// Pedidos de bloco no ar ao mesmo tempo. É o que faz a velocidade não depender da distância.
const JANELA: usize = 64;
const BLOCO: usize = 32 * 1024;
/// O nome do que ainda está chegando, nos dois lados.
const PARCIAL: &str = ".conduit-";

// ---- servidores guardados ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Entrar {
    #[default]
    Senha,
    Chave,
    Agente,
}

impl Entrar {
    pub const TODOS: [Self; 3] = [Self::Senha, Self::Chave, Self::Agente];
    pub fn chave(self) -> &'static str {
        ["senha", "chave", "agente"][self as usize]
    }
    pub fn nome(self) -> &'static str {
        ["Senha", "Arquivo de chave", "Chaves do sistema"][self as usize]
    }
}

/// Um servidor guardado no workspace. A senha e a frase da chave ficam no cofre.
#[derive(Clone, Debug, PartialEq)]
pub struct Perfil {
    pub id: String,
    pub nome: String,
    pub host: String,
    /// Zero quando o arquivo traz algo que não é porta.
    pub porta: u16,
    pub usuario: String,
    pub entrar: Entrar,
    pub chave: String,
    pub raiz: String,
    /// Aceitar os algoritmos que o OpenSSH aposentou, para equipamento velho.
    pub antigo: bool,
    pub cru: Mapa,
}

impl Default for Perfil {
    fn default() -> Self {
        Self { id: super::modelo::novo_id("sftp"), nome: String::new(), host: String::new(), porta: 22, usuario: String::new(), entrar: Entrar::Senha, chave: String::new(), raiz: String::new(), antigo: false, cru: Mapa::new() }
    }
}

impl Perfil {
    pub fn ler(m: &Mapa) -> Self {
        let t = |k: &str| m.get(k).map(texto_de).unwrap_or_default();
        let ou = |a: String, b: String| if a.is_empty() { b } else { a };
        let porta = t("port");
        Self {
            id: ou(t("id"), super::modelo::novo_id("sftp")),
            nome: ou(ou(t("name"), t("host")), "servidor".into()),
            host: t("host"),
            porta: if porta.is_empty() || porta == "0" { 22 } else { porta.trim().parse().unwrap_or(0) },
            usuario: t("user"),
            entrar: Entrar::TODOS.into_iter().find(|e| e.chave() == t("auth")).unwrap_or_default(),
            chave: t("keyFile"),
            raiz: t("root"),
            antigo: m.get("legacy").is_some_and(|v| super::yaml::verdade(v, false)),
            cru: m.clone(),
        }
    }

    pub fn escrever(&self) -> Mapa {
        let mut m = self.cru.clone();
        for (k, v) in [("id", &self.id), ("name", &self.nome), ("host", &self.host)] {
            m.insert(k.into(), v.as_str().into());
        }
        m.insert("port".into(), self.porta.into());
        for (k, v) in [("user", self.usuario.as_str()), ("auth", self.entrar.chave()), ("keyFile", &self.chave), ("root", &self.raiz)] {
            m.insert(k.into(), v.into());
        }
        if self.antigo || m.contains_key("legacy") {
            m.insert("legacy".into(), self.antigo.into());
        }
        m
    }

    pub fn rotulo(&self) -> String {
        let porta = if self.porta == 22 { String::new() } else { format!(":{}", self.porta) };
        if self.usuario.is_empty() { format!("{}{porta}", self.host) } else { format!("{}@{}{porta}", self.usuario, self.host) }
    }

    /// O que impede de conectar, se algo impede.
    pub fn problema(&self) -> Option<String> {
        let h = self.host.trim();
        if h.is_empty() {
            return Some("Falta o endereço do servidor.".into());
        }
        if h.starts_with('-') || h.contains(|c: char| c.is_whitespace() || c.is_control() || "/@\"'".contains(c)) {
            return Some("O endereço do servidor tem um caractere que não pode.".into());
        }
        if self.usuario.trim().is_empty() && self.entrar != Entrar::Agente {
            return Some("Falta o usuário.".into());
        }
        if self.porta == 0 {
            return Some("A porta vai de 1 a 65535.".into());
        }
        if self.entrar == Entrar::Chave {
            if self.chave.trim().is_empty() {
                return Some("Falta apontar o arquivo da chave.".into());
            }
            let p = caminho_da_chave(&self.chave);
            match fs::read(&p) {
                Err(_) => return Some(format!("Não consegui ler a chave em {}.", base::sistema::curto(&p))),
                Ok(b) if b.starts_with(b"PuTTY-User-Key-File") => return Some("Esta chave é do PuTTY. No PuTTYgen, use Conversions e Export OpenSSH key, e aponte o arquivo novo.".into()),
                Ok(b) if b.starts_with(b"ssh-") || b.starts_with(b"ecdsa-") => return Some("Este é o arquivo público. Aponte o da chave privada, que tem o mesmo nome sem .pub.".into()),
                Ok(_) => {}
            }
        }
        None
    }

    pub fn no_cofre(&self, o_que: &str) -> String {
        format!("sftp:{}:{o_que}", self.id)
    }
}

fn caminho_da_chave(t: &str) -> PathBuf {
    match t.trim().strip_prefix("~/") {
        Some(r) => base::sistema::casa().join(r),
        None => t.trim().into(),
    }
}

// ---- nomes ----

/// Nome de arquivo no servidor é uma sequência de bytes, nem sempre UTF-8. O que não for vira um
/// caractere reservado aqui dentro e volta a ser o byte de antes na hora de pedir.
const BYTE: u32 = 0x10_FE00;

fn de_bytes(b: &[u8]) -> String {
    b.utf8_chunks().flat_map(|c| c.valid().chars().chain(c.invalid().iter().map(|b| char::from_u32(BYTE + u32::from(*b)).unwrap()))).collect()
}

fn para_bytes(t: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(t.len());
    for c in t.chars() {
        match (c as u32).checked_sub(BYTE).filter(|n| *n < 256) {
            Some(n) => v.push(n as u8),
            None => v.extend(c.encode_utf8(&mut [0; 4]).bytes()),
        }
    }
    v
}

/// O nome para mostrar. O que não era UTF-8 quase sempre é Latin-1.
pub fn mostrar(t: &str) -> String {
    t.chars().map(|c| (c as u32).checked_sub(BYTE).filter(|n| *n < 256).map_or(c, |n| n as u8 as char)).map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect()
}

pub fn juntar(base: &str, nome: &str) -> String {
    if nome.starts_with('/') { arrumado(nome) } else { arrumado(&format!("{base}/{nome}")) }
}

/// O caminho sem barra repetida, sem `.` e com os `..` resolvidos.
pub fn arrumado(c: &str) -> String {
    let mut v: Vec<&str> = Vec::new();
    for p in c.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                v.pop();
            }
            p => v.push(p),
        }
    }
    format!("/{}", v.join("/"))
}

pub fn pai(c: &str) -> &str {
    let c = c.trim_end_matches('/');
    match c.rfind('/') {
        Some(0) | None => "/",
        Some(i) => &c[..i],
    }
}

pub fn nome_de(c: &str) -> &str {
    c.trim_end_matches('/').rsplit('/').next().unwrap_or_default()
}

/// Um nome remoto pronto para virar arquivo aqui, sem sair da pasta escolhida.
pub fn nome_local(nome: &str) -> String {
    nome_local_em(nome, cfg!(windows))
}

fn nome_local_em(nome: &str, windows: bool) -> String {
    let nome = mostrar(nome);
    if !windows {
        let n = nome.replace(['/', '\0'], "_");
        return if ["", ".", ".."].contains(&n.as_str()) { "arquivo".into() } else { n };
    }
    let limpo: String = nome.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c < ' ' { '_' } else { c }).collect();
    let limpo = limpo.trim_end_matches([' ', '.']);
    if limpo.is_empty() {
        return "arquivo".into();
    }
    // O Windows reserva estes nomes para dispositivos, com qualquer extensão.
    let antes = limpo.split('.').next().unwrap().trim_end().to_lowercase();
    let numerado = |p: &str| antes.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && "123456789¹²³".contains(n));
    if ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&antes.as_str()) || numerado("com") || numerado("lpt") { format!("_{limpo}") } else { limpo.into() }
}

/// Um nome que ainda não existe na pasta: `a.txt`, `a (2).txt`.
pub fn destino_livre(pasta: &Path, nome: &str) -> PathBuf {
    let p = pasta.join(nome_local(nome));
    let (ramo, fim) = (p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
    std::iter::once(p.clone()).chain((2..).map(|n| pasta.join(format!("{ramo} ({n}){fim}")))).find(|p| fs::symlink_metadata(p).is_err()).unwrap()
}

// ---- entradas ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Especie {
    Pasta,
    #[default]
    Arquivo,
    /// Soquete, dispositivo e parecidos: não se abre nem se baixa.
    Outro,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Atributos {
    pub tamanho: u64,
    /// Segundos desde 1970. Zero quando o servidor não diz.
    pub quando: i64,
    pub modo: u32,
    pub dono: Option<(u32, u32)>,
}

impl Atributos {
    fn especie(&self) -> Especie {
        match self.modo & 0o170000 {
            0o040000 => Especie::Pasta,
            0o100000 | 0 => Especie::Arquivo,
            _ => Especie::Outro,
        }
    }
    fn elo(&self) -> bool {
        self.modo & 0o170000 == 0o120000
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entrada {
    pub nome: String,
    pub caminho: String,
    pub especie: Especie,
    /// Para onde aponta, quando é um atalho.
    pub elo: Option<String>,
    /// O atalho aponta para algo que não existe.
    pub quebrado: bool,
    pub atributos: Atributos,
    /// Nome do dono e do grupo, quando o servidor conta.
    pub dono: String,
}

impl Entrada {
    pub fn pasta(&self) -> bool {
        self.especie == Especie::Pasta
    }
    pub fn permissoes(&self) -> String {
        permissoes(self.atributos.modo)
    }
}

/// Do jeito que o `ls -l` mostra.
pub fn permissoes(modo: u32) -> String {
    if modo == 0 {
        return String::new();
    }
    let tipo = match modo & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o140000 => 's',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        _ => '-',
    };
    let mut t = String::from(tipo);
    for (i, (especial, letra)) in [(0o4000, 's'), (0o2000, 's'), (0o1000, 't')].into_iter().enumerate() {
        let m = modo >> (6 - 3 * i);
        t.push(if m & 4 != 0 { 'r' } else { '-' });
        t.push(if m & 2 != 0 { 'w' } else { '-' });
        t.push(match (m & 1 != 0, modo & especial != 0) {
            (true, true) => letra,
            (false, true) => letra.to_ascii_uppercase(),
            (true, false) => 'x',
            _ => '-',
        });
    }
    t
}

// ---- perguntas do ssh ----

#[derive(Clone, Debug, PartialEq)]
pub enum Pergunta {
    /// O servidor ainda não é conhecido. A resposta é `sim`, ou nada.
    Confiar { tipo: String, digital: String },
    Segredo { de: Segredo, texto: String, recusado: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segredo {
    Senha,
    Frase,
    /// Código de duas etapas, ou qualquer outra coisa que o servidor queira saber.
    Codigo,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Falha {
    /// A pessoa desistiu.
    Parado,
    /// A chave do servidor não é a de antes.
    ChaveTrocada { digital: String },
    Outra { motivo: String, detalhe: String },
}

impl fmt::Display for Falha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parado => write!(f, "Conexão cancelada."),
            Self::ChaveTrocada { .. } => write!(f, "A chave deste servidor não é a mesma de antes."),
            Self::Outra { motivo, .. } => write!(f, "{motivo}"),
        }
    }
}
impl std::error::Error for Falha {}

const CHAMADA: &str = "CONDUIT_ASKPASS";

/// Quando é o `ssh` que chama este programa para fazer uma pergunta, leva a pergunta para a janela
/// e escreve a resposta. Devolve o código de saída. Tem que ser a primeira coisa do `main`.
pub fn atender_o_ssh() -> Option<i32> {
    let onde = std::env::var(CHAMADA).ok()?;
    let pergunta = std::env::args().nth(1)?;
    let ida = || -> Result<Vec<u8>> {
        let (porta, senha) = onde.split_once(':').context("chamada torta")?;
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, porta.parse()?))?;
        s.write_all(format!("{senha}\n{pergunta}").as_bytes())?;
        s.shutdown(std::net::Shutdown::Write)?;
        let mut r = Vec::new();
        s.read_to_end(&mut r)?;
        Ok(r)
    };
    Some(match ida() {
        Ok(r) if r.first() == Some(&b'+') => {
            let mut fora = std::io::stdout();
            let certo = fora.write_all(&r[1..]).and_then(|()| fora.write_all(b"\n")).and_then(|()| fora.flush());
            i32::from(certo.is_err())
        }
        _ => 1,
    })
}

fn entender(texto: &str) -> Pergunta {
    if texto.contains("(yes/no") || texto.starts_with("Please type 'yes'") {
        // A frase muda de uma versão para outra: `is SHA256:x.` virou `is: SHA256:x`.
        let digital = texto.split_whitespace().find(|p| p.starts_with("SHA256:")).unwrap_or_default().trim_end_matches('.').to_owned();
        let tipo = texto.split_once(" key fingerprint is").and_then(|(a, _)| a.split_whitespace().last()).unwrap_or_default().to_owned();
        return Pergunta::Confiar { tipo, digital };
    }
    let b = texto.to_lowercase();
    let de = if b.contains("passphrase") {
        Segredo::Frase
    } else if ["code", "código", "codigo", "token", "otp", "one-time", "verification", "duo"].iter().any(|p| b.contains(p)) {
        Segredo::Codigo
    } else if ["password", "senha", "contraseña"].iter().any(|p| b.contains(p)) {
        Segredo::Senha
    } else {
        Segredo::Codigo
    };
    // O ssh põe `(usuario@host)` na frente do que veio do servidor.
    let limpo = texto.trim();
    let limpo = limpo.strip_prefix('(').and_then(|t| t.split_once(") ")).map_or(limpo, |(_, t)| t);
    Pergunta::Segredo { de, texto: limpo.trim_end_matches(':').trim().into(), recusado: false }
}

// ---- conexão ----

/// Por que o servidor não fez o que foi pedido.
#[derive(Debug)]
enum Nao {
    Status(u32, String),
    Caiu,
}

impl fmt::Display for Nao {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status(2, _) => write!(f, "não existe"),
            Self::Status(3, _) => write!(f, "sem permissão"),
            Self::Status(8, _) => write!(f, "o servidor não sabe fazer isso"),
            Self::Status(4, t) if t.is_empty() || t == "Failure" => write!(f, "o servidor recusou"),
            Self::Status(_, t) => write!(f, "{t}"),
            Self::Caiu => write!(f, "a conexão caiu"),
        }
    }
}
impl std::error::Error for Nao {}

type R<T> = std::result::Result<T, Nao>;
type Volta = (u8, Vec<u8>);

struct Dentro {
    ida: Mutex<Option<ChildStdin>>,
    esperando: Mutex<Option<HashMap<u32, SyncSender<Volta>>>>,
    proximo: AtomicU32,
    fechada: AtomicBool,
    extensoes: Mutex<HashMap<String, String>>,
    bloco: AtomicU32,
    filho: Mutex<Child>,
    grupo: Grupo,
    conversa: Arc<Mutex<Conversa>>,
}

/// O que o `ssh` contou enquanto ligava.
#[derive(Default)]
struct Conversa {
    linhas: VecDeque<String>,
    digital: String,
    programa: String,
    como: String,
}

#[derive(Clone)]
pub struct Conexao(Arc<Dentro>);

impl Drop for Dentro {
    fn drop(&mut self) {
        self.encerrar();
        let _ = self.filho.lock().unwrap().wait();
    }
}

impl Dentro {
    fn encerrar(&self) {
        self.fechada.store(true, Ordering::Relaxed);
        // Quem estava esperando resposta acorda com a notícia.
        self.esperando.lock().unwrap().take();
        self.grupo.encerrar(true);
    }
}

/// Uma resposta que ainda vem.
struct Espera(R<Receiver<Volta>>);

impl Espera {
    fn volta(self) -> R<Volta> {
        self.0?.recv().map_err(|_| Nao::Caiu)
    }
    fn certo(self) -> R<()> {
        let (tipo, corpo) = self.volta()?;
        recusa(tipo, &corpo)
    }
    fn alca(self) -> R<Vec<u8>> {
        let (tipo, corpo) = self.volta()?;
        if tipo != 102 {
            recusa(tipo, &corpo)?;
        }
        Leitor(&corpo).bytes().map(<[u8]>::to_vec).ok_or(Nao::Caiu)
    }
    fn atributos(self) -> R<Atributos> {
        let (tipo, corpo) = self.volta()?;
        if tipo != 105 {
            recusa(tipo, &corpo)?;
        }
        Leitor(&corpo).atributos().ok_or(Nao::Caiu)
    }
    /// Um nome só, como o de `realpath` e o de `readlink`.
    fn nome(self) -> R<String> {
        let (tipo, corpo) = self.volta()?;
        if tipo != 104 {
            recusa(tipo, &corpo)?;
        }
        let mut l = Leitor(&corpo);
        l.u32().and_then(|_| l.bytes()).map(de_bytes).ok_or(Nao::Caiu)
    }
}

/// Um STATUS que não é OK vira erro, e qualquer resposta fora de hora também.
fn recusa(tipo: u8, corpo: &[u8]) -> R<()> {
    if tipo != 101 {
        return Err(Nao::Status(4, format!("resposta {tipo} fora de hora")));
    }
    let mut l = Leitor(corpo);
    match l.u32() {
        Some(0) => Ok(()),
        Some(c) => Err(Nao::Status(c, l.bytes().map(|b| mostrar(&de_bytes(b))).unwrap_or_default())),
        None => Err(Nao::Caiu),
    }
}

struct Leitor<'a>(&'a [u8]);
impl<'a> Leitor<'a> {
    fn tomar(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u32(&mut self) -> Option<u32> {
        self.tomar(4).map(|b| u32::from_be_bytes(b.try_into().unwrap()))
    }
    fn u64(&mut self) -> Option<u64> {
        self.tomar(8).map(|b| u64::from_be_bytes(b.try_into().unwrap()))
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        self.tomar(n)
    }
    fn atributos(&mut self) -> Option<Atributos> {
        let f = self.u32()?;
        let mut a = Atributos::default();
        if f & 1 != 0 {
            a.tamanho = self.u64()?;
        }
        if f & 2 != 0 {
            a.dono = Some((self.u32()?, self.u32()?));
        }
        if f & 4 != 0 {
            a.modo = self.u32()?;
        }
        if f & 8 != 0 {
            self.u32()?;
            a.quando = i64::from(self.u32()?);
        }
        if f & 0x8000_0000 != 0 {
            for _ in 0..self.u32()? {
                self.bytes()?;
                self.bytes()?;
            }
        }
        Some(a)
    }
}

struct Escritor(Vec<u8>);
impl Escritor {
    fn novo() -> Self {
        Self(Vec::with_capacity(64))
    }
    fn u32(mut self, n: u32) -> Self {
        self.0.extend(n.to_be_bytes());
        self
    }
    fn u64(mut self, n: u64) -> Self {
        self.0.extend(n.to_be_bytes());
        self
    }
    fn bytes(self, b: &[u8]) -> Self {
        let mut s = self.u32(b.len() as u32);
        s.0.extend_from_slice(b);
        s
    }
    fn texto(self, t: &str) -> Self {
        self.bytes(&para_bytes(t))
    }
}

/// Um arquivo aberto no servidor, que fecha sozinho.
struct Alca<'a>(&'a Conexao, Vec<u8>);
impl Drop for Alca<'_> {
    fn drop(&mut self) {
        self.0.pedir(4, Escritor::novo().bytes(&self.1));
    }
}
impl Alca<'_> {
    fn fechar(self) -> R<()> {
        let r = self.0.pedir(4, Escritor::novo().bytes(&self.1)).certo();
        std::mem::forget(self);
        r
    }
}

const LER: u32 = 1;
const ESCREVER: u32 = 2;
const CRIAR: u32 = 8;
const NOVO: u32 = 0x20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ficha {
    pub digital: String,
    pub programa: String,
    pub como: String,
}

impl Conexao {
    /// Conecta. `guardados` são a senha e a frase do cofre, usados antes de perguntar. `confiar` é a
    /// impressão digital que a pessoa aceitou no lugar da antiga.
    pub fn abrir(p: &Perfil, conhecidos: &Path, guardados: (&str, &str), confiar: Option<&str>, perguntar: &mut dyn FnMut(Pergunta) -> Option<String>, parar: &Parar) -> std::result::Result<Self, Falha> {
        let outra = |motivo: String| Falha::Outra { motivo, detalhe: String::new() };
        if let Some(e) = p.problema() {
            return Err(outra(e));
        }
        let ssh = achar("ssh").ok_or_else(|| outra(if cfg!(windows) { "Falta o Cliente OpenSSH do Windows. Ele fica em Configurações, Sistema, Recursos opcionais.".into() } else { "Falta o programa ssh, do pacote openssh.".into() }))?;
        if let Some(pasta) = conhecidos.parent() {
            super::cofre::criar_so_minha(pasta).map_err(|e| outra(format!("{e:#}")))?;
        }
        if confiar.is_some() {
            esquecer(conhecidos, &p.host, p.porta).map_err(|e| outra(format!("Não consegui esquecer a chave antiga: {e:#}")))?;
        }

        let escuta = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|e| e.set_nonblocking(true).map(|()| e)).map_err(|e| outra(format!("Não consegui preparar a conexão: {e}")))?;
        let porta = escuta.local_addr().map(|a| a.port()).unwrap_or_default();
        let senha = super::modelo::sorteio(24);

        let mut c = comando(ssh);
        let o = |c: &mut Command, t: &str| {
            c.arg(format!("-o{t}"));
        };
        c.arg("-v");
        for t in ["ForwardX11=no", "ForwardAgent=no", "PermitLocalCommand=no", "ClearAllForwardings=yes", "RequestTTY=no", "RemoteCommand=none", "ControlMaster=no", "ControlPath=none", "StrictHostKeyChecking=ask", "HashKnownHosts=no", "UpdateHostKeys=no", "VisualHostKey=no", "FingerprintHash=sha256", "ConnectTimeout=20", "ServerAliveInterval=30", "ServerAliveCountMax=3", "NumberOfPasswordPrompts=3"] {
            o(&mut c, t);
        }
        // Quem a pessoa já conhece no terminal não precisa ser confirmado de novo aqui.
        let aspas = |p: &Path| format!("\"{}\"", p.display().to_string().replace('\\', "/"));
        let dela = base::sistema::casa().join(".ssh/known_hosts");
        o(&mut c, &if confiar.is_none() && dela.is_file() { format!("UserKnownHostsFile={} {}", aspas(conhecidos), aspas(&dela)) } else { format!("UserKnownHostsFile={}", aspas(conhecidos)) });
        match p.entrar {
            Entrar::Senha => {
                o(&mut c, "PubkeyAuthentication=no");
                o(&mut c, "PreferredAuthentications=password,keyboard-interactive");
            }
            Entrar::Chave => {
                o(&mut c, "IdentitiesOnly=yes");
                o(&mut c, "PreferredAuthentications=publickey,keyboard-interactive");
                c.arg("-i").arg(caminho_da_chave(&p.chave));
            }
            Entrar::Agente => o(&mut c, "PreferredAuthentications=publickey,keyboard-interactive"),
        }
        if p.antigo {
            for t in ["HostKeyAlgorithms=+ssh-rsa", "PubkeyAcceptedAlgorithms=+ssh-rsa", "KexAlgorithms=+diffie-hellman-group14-sha1,diffie-hellman-group-exchange-sha1,diffie-hellman-group1-sha1", "Ciphers=+aes128-cbc,aes256-cbc,3des-cbc", "MACs=+hmac-sha1", "RequiredRSASize=1024"] {
                o(&mut c, t);
            }
        }
        if !p.usuario.trim().is_empty() {
            c.arg("-l").arg(p.usuario.trim());
        }
        // A porta 22 é a de sempre, e deixar de fora permite que `~/.ssh/config` diga outra.
        if p.porta != 22 {
            c.arg("-p").arg(p.porta.to_string());
        }
        c.args(["-s", "--", p.host.trim(), "sftp"]);
        c.env("SSH_ASKPASS", este_programa()).env("SSH_ASKPASS_REQUIRE", "force").env(CHAMADA, format!("{porta}:{senha}")).env("LC_ALL", "C");
        if std::env::var_os("DISPLAY").is_none() {
            c.env("DISPLAY", ":0");
        }

        let con = match Self::por_comando(c) {
            Ok(c) => c,
            Err(e) => return Err(outra(format!("Não consegui abrir o ssh: {e}"))),
        };
        let conversa = con.0.conversa.clone();
        let mut usados: Vec<Segredo> = Vec::new();
        let mut conhecida = confiar.map(str::to_owned);
        let mut responder = |texto: &str| -> Option<String> {
            let mut q = entender(texto);
            if let Pergunta::Confiar { tipo, digital } = &mut q
                && digital.is_empty()
                && let Some((t, d)) = conversa.lock().unwrap().digital.split_once(' ')
            {
                (*tipo, *digital) = (t.into(), d.into());
            }
            match &q {
                Pergunta::Confiar { digital, .. } if !digital.is_empty() && conhecida.take().is_some_and(|c| c == *digital) => Some("yes".into()),
                Pergunta::Confiar { .. } => perguntar(q).map(|_| "yes".into()),
                Pergunta::Segredo { de, texto, .. } => {
                    let recusado = usados.contains(de);
                    usados.push(*de);
                    let guardado = match de {
                        Segredo::Senha => guardados.0,
                        Segredo::Frase => guardados.1,
                        Segredo::Codigo => "",
                    };
                    if !recusado && !guardado.is_empty() { Some(guardado.to_owned()) } else { perguntar(Pergunta::Segredo { de: *de, texto: texto.clone(), recusado }) }
                }
            }
        };
        // Espera a apresentação do servidor, atendendo as perguntas que vierem no caminho.
        let (avisa, chegou) = sync_channel(1);
        let ajudante = con.clone();
        thread::spawn(move || avisa.send(ajudante.apresentar()));
        loop {
            match chegou.recv_timeout(Duration::from_millis(15)) {
                Ok(Ok(())) => return Ok(con),
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                    // Um instante para o `ssh` terminar de contar o motivo.
                    let limite = Instant::now() + Duration::from_millis(800);
                    while Instant::now() < limite && matches!(con.0.filho.lock().unwrap().try_wait(), Ok(None)) {
                        thread::sleep(Duration::from_millis(10));
                    }
                    thread::sleep(Duration::from_millis(30));
                    return Err(if parar.pedido() { Falha::Parado } else { traduzir(&con.0.conversa.lock().unwrap().linhas.iter().cloned().collect::<Vec<_>>(), p) });
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if parar.pedido() {
                con.fechar();
                return Err(Falha::Parado);
            }
            if let Ok((mut s, _)) = escuta.accept() {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut b = Vec::new();
                if (&mut s).take(1 << 16).read_to_end(&mut b).is_err() {
                    continue;
                }
                let t = String::from_utf8_lossy(&b).into_owned();
                if let Some((quem, pergunta)) = t.split_once('\n')
                    && quem == senha
                {
                    // Sem resposta, o `ssh` tentaria de novo com uma senha vazia.
                    let Some(r) = responder(pergunta).filter(|_| !parar.pedido()) else {
                        con.fechar();
                        return Err(Falha::Parado);
                    };
                    let _ = s.write_all(&[b"+", r.as_bytes()].concat());
                }
            }
        }
    }

    /// Fala SFTP com um programa qualquer, pela entrada e pela saída dele.
    pub fn por_comando(mut c: Command) -> Result<Self> {
        // O `ssh` não pode ficar preso à thread que o abriu, porque ela termina antes dele.
        let mut filho = proteger(&mut c, false).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let grupo = Grupo::de(&filho, true);
        let ida = filho.stdin.take();
        let volta = filho.stdout.take().unwrap();
        let erros = filho.stderr.take().unwrap();
        let conversa = Arc::new(Mutex::new(Conversa::default()));
        let d = Arc::new(Dentro {
            ida: Mutex::new(ida),
            esperando: Mutex::new(Some(HashMap::new())),
            proximo: AtomicU32::new(1),
            fechada: AtomicBool::new(false),
            extensoes: Mutex::default(),
            bloco: AtomicU32::new(BLOCO as u32),
            filho: Mutex::new(filho),
            grupo,
            conversa: conversa.clone(),
        });
        thread::spawn(move || ouvir_erros(BufReader::new(erros), &conversa));
        let fraco = Arc::downgrade(&d);
        thread::spawn(move || {
            let mut volta = BufReader::with_capacity(1 << 18, volta);
            let mut ler = || -> std::io::Result<(u8, Vec<u8>)> {
                let mut n = [0; 4];
                volta.read_exact(&mut n)?;
                let n = u32::from_be_bytes(n) as usize;
                if n == 0 || n > 1 << 25 {
                    return Err(ErrorKind::InvalidData.into());
                }
                let mut b = vec![0; n];
                volta.read_exact(&mut b)?;
                let tipo = b.remove(0);
                Ok((tipo, b))
            };
            while let Ok((tipo, mut b)) = ler() {
                let Some(d) = fraco.upgrade() else { return };
                // A apresentação não tem número. As outras respostas dizem de qual pedido são.
                let id = if tipo == 2 { 0 } else if b.len() >= 4 { u32::from_be_bytes(b.drain(..4).collect::<Vec<_>>().try_into().unwrap()) } else { break };
                let quem = d.esperando.lock().unwrap().as_mut().and_then(|m| m.remove(&id));
                if let Some(q) = quem {
                    let _ = q.try_send((tipo, b));
                }
            }
            if let Some(d) = fraco.upgrade() {
                d.fechada.store(true, Ordering::Relaxed);
                d.esperando.lock().unwrap().take();
            }
        });
        Ok(Self(d))
    }

    /// Combina a versão com o servidor.
    pub fn apresentar(&self) -> Result<()> {
        let (avisa, chegou) = sync_channel(1);
        self.0.esperando.lock().unwrap().as_mut().context("a conexão caiu")?.insert(0, avisa);
        self.escrever(&[0, 0, 0, 5, 1, 0, 0, 0, 3])?;
        let (_, b) = chegou.recv().map_err(|_| Nao::Caiu)?;
        let mut l = Leitor(&b);
        ensure!(l.u32().is_some_and(|v| v >= 3), "O servidor fala uma versão antiga demais do SFTP.");
        let mut m = HashMap::new();
        while let (Some(k), Some(v)) = (l.bytes(), l.bytes()) {
            m.insert(de_bytes(k), de_bytes(v));
        }
        let limites = m.contains_key("limits@openssh.com");
        *self.0.extensoes.lock().unwrap() = m;
        if limites && let Ok((201, b)) = self.pedir(200, Escritor::novo().texto("limits@openssh.com")).volta() {
            let mut l = Leitor(&b);
            let (_, le, escreve) = (l.u64(), l.u64().unwrap_or(0), l.u64().unwrap_or(0));
            let n = le.min(escreve).min(255 * 1024);
            if n > BLOCO as u64 {
                self.0.bloco.store(n as u32, Ordering::Relaxed);
            }
        }
        Ok(())
    }

    fn escrever(&self, b: &[u8]) -> R<()> {
        let mut ida = self.0.ida.lock().unwrap();
        ida.as_mut().and_then(|i| i.write_all(b).ok()).ok_or(Nao::Caiu)
    }

    fn pedir(&self, tipo: u8, corpo: Escritor) -> Espera {
        let id = self.0.proximo.fetch_add(1, Ordering::Relaxed).max(1);
        let (avisa, chegou) = sync_channel(1);
        match self.0.esperando.lock().unwrap().as_mut() {
            Some(m) => m.insert(id, avisa),
            None => return Espera(Err(Nao::Caiu)),
        };
        let mut b = Vec::with_capacity(corpo.0.len() + 9);
        b.extend((corpo.0.len() as u32 + 5).to_be_bytes());
        b.push(tipo);
        b.extend(id.to_be_bytes());
        b.extend(corpo.0);
        Espera(self.escrever(&b).map(|()| chegou))
    }

    fn sabe(&self, extensao: &str) -> bool {
        self.0.extensoes.lock().unwrap().contains_key(extensao)
    }

    pub fn aberta(&self) -> bool {
        !self.0.fechada.load(Ordering::Relaxed)
    }

    pub fn fechar(&self) {
        self.0.encerrar();
    }

    pub fn ficha(&self) -> Ficha {
        let c = self.0.conversa.lock().unwrap();
        Ficha { digital: c.digital.clone(), programa: c.programa.clone(), como: c.como.clone() }
    }

    // ---- olhar ----

    /// A pasta em que abrir: a do servidor guardado, senão a do usuário.
    pub fn inicio(&self, raiz: &str) -> String {
        let r = raiz.trim();
        for c in [r.strip_prefix("~/").unwrap_or(r), "."] {
            if !c.is_empty()
                && let Ok(c) = self.pedir(16, Escritor::novo().texto(if c == "~" { "." } else { c })).nome()
                && self.pedir(17, Escritor::novo().texto(&c)).atributos().is_ok_and(|a| a.especie() == Especie::Pasta || a.modo == 0)
            {
                return arrumado(&c);
            }
        }
        "/".into()
    }

    pub fn ver(&self, c: &str) -> Result<Atributos> {
        self.pedir(17, Escritor::novo().texto(c)).atributos().with_context(|| format!("Não consegui olhar {}", mostrar(c)))
    }

    pub fn listar(&self, pasta: &str) -> Result<Vec<Entrada>> {
        self.listar_em(pasta).with_context(|| format!("Não consegui abrir {}", mostrar(pasta)))
    }

    fn listar_em(&self, pasta: &str) -> R<Vec<Entrada>> {
        let a = Alca(self, self.pedir(11, Escritor::novo().texto(pasta)).alca()?);
        let mut v: Vec<Entrada> = Vec::new();
        loop {
            let (tipo, b) = self.pedir(12, Escritor::novo().bytes(&a.1)).volta()?;
            if tipo != 104 {
                match recusa(tipo, &b) {
                    Err(Nao::Status(1, _)) => break,
                    r => r?,
                }
                break;
            }
            let mut l = Leitor(&b);
            let n = l.u32().unwrap_or(0);
            for _ in 0..n {
                let (Some(nome), Some(longo), Some(mut at)) = (l.bytes(), l.bytes(), l.atributos()) else { return Err(Nao::Caiu) };
                if [&b"."[..], b"..", b""].contains(&nome) {
                    continue;
                }
                let nome = de_bytes(nome);
                let longo = mostrar(&de_bytes(longo));
                let campos: Vec<&str> = longo.split_whitespace().take(4).collect();
                let como_ls = campos.len() == 4 && campos[0].len() >= 10 && "-dlscbp".contains(&campos[0][..1]);
                if at.modo == 0 && como_ls {
                    at.modo = match &campos[0][..1] {
                        "d" => 0o040000,
                        "l" => 0o120000,
                        _ => 0o100000,
                    };
                }
                let dono = if como_ls { format!("{} {}", campos[2], campos[3]) } else { at.dono.map(|(u, g)| format!("{u} {g}")).unwrap_or_default() };
                v.push(Entrada { caminho: juntar(pasta, &nome), nome, especie: at.especie(), atributos: at, dono, ..Default::default() });
            }
        }
        drop(a);
        // O que está do outro lado do atalho é que diz se dá para entrar.
        let elos: Vec<_> = v.iter_mut().filter(|e| e.atributos.elo()).map(|e| (self.pedir(17, Escritor::novo().texto(&e.caminho)), self.pedir(19, Escritor::novo().texto(&e.caminho)), e)).collect();
        for (alvo, nome, e) in elos {
            e.elo = Some(nome.nome().unwrap_or_default());
            match alvo.atributos() {
                Ok(a) => {
                    e.especie = a.especie();
                    e.atributos.tamanho = a.tamanho;
                    e.atributos.quando = a.quando;
                }
                Err(Nao::Caiu) => return Err(Nao::Caiu),
                Err(_) => {
                    e.quebrado = true;
                    e.especie = Especie::Outro;
                }
            }
        }
        Ok(v)
    }

    /// Bytes livres e o total do disco daquela pasta.
    pub fn espaco(&self, c: &str) -> Option<(u64, u64)> {
        if !self.sabe("statvfs@openssh.com") {
            return None;
        }
        let (tipo, b) = self.pedir(200, Escritor::novo().texto("statvfs@openssh.com").texto(c)).volta().ok()?;
        let mut l = Leitor(&b);
        let n: Vec<u64> = if tipo == 201 { (0..5).map_while(|_| l.u64()).collect() } else { return None };
        // bloco, fração, total, livres, livres para quem não é root
        (n.len() == 5).then(|| (n[4].saturating_mul(n[1]), n[2].saturating_mul(n[1])))
    }

    /// O começo do arquivo, e se havia mais.
    pub fn espiar(&self, c: &str, limite: usize) -> Result<(Vec<u8>, bool)> {
        let mut v = Vec::new();
        self.ler_blocos(c, Some(limite as u64 + 1), &Parar::default(), &mut |onde, b| {
            let fim = onde as usize + b.len();
            if v.len() < fim {
                v.resize(fim, 0);
            }
            v[onde as usize..fim].copy_from_slice(b);
            Ok(())
        })
        .with_context(|| format!("Não consegui abrir {}", mostrar(nome_de(c))))?;
        let mais = v.len() > limite;
        v.truncate(limite);
        Ok((v, mais))
    }

    /// Lê com vários pedidos no ar. Os blocos chegam em qualquer ordem, e quem recebe sabe onde pôr.
    fn ler_blocos(&self, c: &str, limite: Option<u64>, parar: &Parar, por: &mut dyn FnMut(u64, &[u8]) -> Result<()>) -> Result<()> {
        let a = Alca(self, self.pedir(3, Escritor::novo().texto(c).u32(LER).u32(0)).alca()?);
        let bloco = u64::from(self.0.bloco.load(Ordering::Relaxed));
        let pedir = |de: u64, n: u64| (de, n, self.pedir(5, Escritor::novo().bytes(&a.1).u64(de).u32(n as u32)));
        let teto = limite.unwrap_or(u64::MAX);
        let mut fila = VecDeque::new();
        let (mut proximo, mut fim) = (0u64, false);
        // Começa com poucos pedidos, para um arquivo pequeno não custar dezenas de idas à toa.
        let mut janela = 2;
        loop {
            while !fim && fila.len() < janela && proximo < teto {
                let n = bloco.min(teto - proximo);
                fila.push_back(pedir(proximo, n));
                proximo += n;
            }
            let Some((de, n, r)) = fila.pop_front() else { break };
            if parar.pedido() {
                bail!(Falha::Parado);
            }
            let (tipo, b) = r.volta()?;
            if tipo != 103 {
                match recusa(tipo, &b) {
                    Err(Nao::Status(1, _)) => {
                        fim = true;
                        continue;
                    }
                    r => r?,
                }
            }
            let d = Leitor(&b).bytes().ok_or(Nao::Caiu)?;
            if d.is_empty() {
                fim = true;
                continue;
            }
            por(de, d)?;
            // Veio menos do que pedi: o resto volta para a fila.
            if (d.len() as u64) < n {
                fila.push_front(pedir(de + d.len() as u64, n - d.len() as u64));
            }
            janela = (janela * 2).min(JANELA);
        }
        Ok(())
    }

    // ---- levar e trazer ----

    /// Baixa para um nome provisório e só troca no fim. `andou` recebe quantos bytes já vieram.
    pub fn baixar(&self, remoto: &str, local: &Path, parar: &Parar, andou: &mut dyn FnMut(u64)) -> Result<()> {
        let nome = mostrar(nome_de(remoto));
        let mut faz = || -> Result<()> {
            let pasta = local.parent().context("sem pasta de destino")?;
            fs::create_dir_all(pasta)?;
            let at = self.pedir(17, Escritor::novo().texto(remoto)).atributos()?;
            ensure!(at.especie() == Especie::Arquivo, "não é um arquivo comum");
            if let Some(livre) = base::sistema::espaco_livre(pasta) {
                ensure!(at.tamanho < livre, "o arquivo tem {} e só há {} livres aqui", base::texto::tamanho(at.tamanho), base::texto::tamanho(livre));
            }
            let parcial = Provisorio(pasta.join(format!("{PARCIAL}{}.parcial", super::modelo::sorteio(8))));
            let mut f = File::options().write(true).create_new(true).open(&parcial.0)?;
            let (mut veio, mut onde) = (0u64, 0u64);
            self.ler_blocos(remoto, None, parar, &mut |de, b| {
                if de != onde {
                    f.seek(SeekFrom::Start(de))?;
                }
                f.write_all(b)?;
                onde = de + b.len() as u64;
                veio += b.len() as u64;
                andou(veio);
                Ok(())
            })?;
            if at.quando > 0 {
                let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs(at.quando as u64));
            }
            drop(f);
            fs::rename(&parcial.0, local)?;
            Ok(())
        };
        faz().map_err(|e| com_motivo(e, format!("Não consegui baixar {nome}")))
    }

    /// Envia para um nome provisório e só troca no fim, para uma queda não estragar o que havia lá.
    pub fn enviar(&self, local: &Path, remoto: &str, parar: &Parar, andou: &mut dyn FnMut(u64)) -> Result<()> {
        let mut faz = || -> Result<()> {
            ensure!(fs::metadata(local)?.is_file(), "não é um arquivo comum");
            self.publicar(&mut File::open(local)?, remoto, parar, andou)
        };
        faz().map_err(|e| com_motivo(e, format!("Não consegui enviar {}", local.file_name().unwrap_or_default().to_string_lossy())))
    }

    /// Grava um conteúdo inteiro, do mesmo jeito seguro.
    pub fn gravar(&self, remoto: &str, bytes: &[u8]) -> Result<()> {
        self.publicar(&mut &*bytes, remoto, &Parar::default(), &mut |_| {}).map_err(|e| com_motivo(e, format!("Não consegui gravar {}", mostrar(nome_de(remoto)))))
    }

    fn publicar(&self, de: &mut dyn Read, remoto: &str, parar: &Parar, andou: &mut dyn FnMut(u64)) -> Result<()> {
        // Quando o destino é um atalho, troca o arquivo de verdade e o atalho continua lá.
        let mut destino = remoto.to_owned();
        let havia = match self.pedir(7, Escritor::novo().texto(remoto)).atributos() {
            Ok(a) if a.elo() => {
                let alvo = self.pedir(17, Escritor::novo().texto(remoto)).atributos().map_err(|_| anyhow::anyhow!("o destino é um atalho que aponta para nada"))?;
                destino = self.pedir(16, Escritor::novo().texto(remoto)).nome()?;
                Some(alvo)
            }
            Ok(a) => Some(a),
            Err(Nao::Status(2, _)) => None,
            Err(e) => return Err(e.into()),
        };
        ensure!(havia.as_ref().is_none_or(|a| a.especie() == Especie::Arquivo), "já existe uma pasta com este nome");
        let parcial = juntar(pai(&destino), &format!("{PARCIAL}{}.parcial", super::modelo::sorteio(8)));
        // Quem troca um arquivo privado não o deixa aberto nem enquanto envia.
        let e = Escritor::novo().texto(&parcial).u32(ESCREVER | CRIAR | NOVO);
        let e = if havia.is_some() { e.u32(4).u32(0o600) } else { e.u32(0) };
        let a = Alca(self, self.pedir(3, e).alca()?);
        let r = (|| -> Result<()> {
            let foi = self.escrever_blocos(&a.1, de, parar, andou)?;
            a.fechar()?;
            let la = self.pedir(17, Escritor::novo().texto(&parcial)).atributos()?;
            ensure!(la.tamanho == foi, "o servidor ficou com {} de {}", base::texto::tamanho(la.tamanho), base::texto::tamanho(foi));
            if let Some(h) = &havia
                && h.modo != 0
            {
                self.pedir(9, Escritor::novo().texto(&parcial).u32(4).u32(h.modo & 0o7777)).certo()?;
            }
            self.trocar(&parcial, &destino, havia.is_some())
        })();
        if r.is_err() {
            let _ = self.pedir(13, Escritor::novo().texto(&parcial)).certo();
        }
        r
    }

    fn escrever_blocos(&self, alca: &[u8], de: &mut dyn Read, parar: &Parar, andou: &mut dyn FnMut(u64)) -> Result<u64> {
        let mut fila: VecDeque<(u64, Espera)> = VecDeque::new();
        let mut b = vec![0; self.0.bloco.load(Ordering::Relaxed) as usize];
        let (mut onde, mut foi) = (0u64, 0u64);
        loop {
            let mut n = 0;
            while n < b.len() {
                match de.read(&mut b[n..]) {
                    Ok(0) => break,
                    Ok(k) => n += k,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if n > 0 {
                fila.push_back((n as u64, self.pedir(6, Escritor::novo().bytes(alca).u64(onde).bytes(&b[..n]))));
                onde += n as u64;
            }
            while fila.len() >= JANELA || (n == 0 && !fila.is_empty()) {
                let (n, r) = fila.pop_front().unwrap();
                r.certo()?;
                foi += n;
                andou(foi);
                if parar.pedido() {
                    bail!(Falha::Parado);
                }
            }
            if parar.pedido() {
                bail!(Falha::Parado);
            }
            if n == 0 {
                return Ok(foi);
            }
        }
    }

    /// Põe `de` no lugar de `para`. Sem a troca atômica, o que havia espera ao lado até dar certo.
    fn trocar(&self, de: &str, para: &str, havia: bool) -> Result<()> {
        match self.renomear_em(de, para) {
            Ok(()) => return Ok(()),
            Err(Nao::Caiu) => bail!(Nao::Caiu),
            Err(e) if !havia => bail!(e),
            Err(_) => {}
        }
        let antigo = juntar(pai(para), &format!("{PARCIAL}{}.antigo", super::modelo::sorteio(8)));
        let simples = |a: &str, b: &str| self.pedir(18, Escritor::novo().texto(a).texto(b)).certo();
        simples(para, &antigo).context("o servidor não deixa trocar este arquivo")?;
        if let Err(e) = simples(de, para) {
            let voltou = simples(&antigo, para).is_ok();
            return Err(anyhow::Error::from(e).context(if voltou { "o servidor não deixou publicar, e o arquivo de antes continua no lugar".into() } else { format!("o servidor não deixou publicar, e o arquivo de antes ficou com o nome {}", nome_de(&antigo)) }));
        }
        let _ = self.pedir(13, Escritor::novo().texto(&antigo)).certo();
        Ok(())
    }

    fn renomear_em(&self, de: &str, para: &str) -> R<()> {
        if self.sabe("posix-rename@openssh.com") {
            match self.pedir(200, Escritor::novo().texto("posix-rename@openssh.com").texto(de).texto(para)).certo() {
                Err(Nao::Status(8, _)) => {}
                r => return r,
            }
        }
        self.pedir(18, Escritor::novo().texto(de).texto(para)).certo()
    }

    // ---- arrumar ----

    /// Muda o nome ou o lugar, sem passar por cima do que já existe.
    pub fn renomear(&self, de: &str, para: &str) -> Result<()> {
        ensure!(de == para || self.pedir(7, Escritor::novo().texto(para)).atributos().is_err() || (de.to_lowercase() == para.to_lowercase()), "Já existe {} nesta pasta.", mostrar(nome_de(para)));
        self.renomear_em(de, para).with_context(|| format!("Não consegui renomear {}", mostrar(nome_de(de))))
    }

    pub fn criar_pasta(&self, c: &str) -> Result<()> {
        ensure!(self.pedir(7, Escritor::novo().texto(c)).atributos().is_err(), "Já existe {} nesta pasta.", mostrar(nome_de(c)));
        self.pedir(14, Escritor::novo().texto(c).u32(0)).certo().with_context(|| format!("Não consegui criar {}", mostrar(nome_de(c))))
    }

    pub fn criar_arquivo(&self, c: &str) -> Result<()> {
        ensure!(self.pedir(7, Escritor::novo().texto(c)).atributos().is_err(), "Já existe {} nesta pasta.", mostrar(nome_de(c)));
        let a = Alca(self, self.pedir(3, Escritor::novo().texto(c).u32(ESCREVER | CRIAR | NOVO).u32(0)).alca().with_context(|| format!("Não consegui criar {}", mostrar(nome_de(c))))?);
        a.fechar()?;
        Ok(())
    }

    pub fn mudar_modo(&self, c: &str, modo: u32) -> Result<()> {
        self.pedir(9, Escritor::novo().texto(c).u32(4).u32(modo & 0o7777)).certo().with_context(|| format!("Não consegui mudar as permissões de {}", mostrar(nome_de(c))))
    }

    /// Tudo o que há dentro, com o caminho a partir da pasta. Um atalho para pasta não é seguido.
    pub fn percorrer(&self, pasta: &str, parar: &Parar) -> Result<Vec<(String, Entrada)>> {
        let mut v = Vec::new();
        let mut fila = VecDeque::from([(String::new(), pasta.to_owned())]);
        while let Some((antes, p)) = fila.pop_front() {
            ensure!(!parar.pedido(), Falha::Parado);
            for e in self.listar(&p)? {
                let rel = if antes.is_empty() { e.nome.clone() } else { format!("{antes}/{}", e.nome) };
                if e.pasta() && e.elo.is_none() {
                    fila.push_back((rel.clone(), e.caminho.clone()));
                }
                v.push((rel, e));
            }
        }
        Ok(v)
    }

    /// Apaga de vez. Numa pasta, apaga primeiro o que há dentro. De um atalho, só o atalho.
    pub fn apagar(&self, e: &Entrada, parar: &Parar, andou: &mut dyn FnMut(usize)) -> Result<()> {
        let um = |c: &str, pasta: bool| self.pedir(if pasta { 15 } else { 13 }, Escritor::novo().texto(c)).certo().with_context(|| format!("Não consegui apagar {}", mostrar(nome_de(c))));
        if !e.pasta() || e.elo.is_some() {
            um(&e.caminho, false)?;
            andou(1);
            return Ok(());
        }
        let tudo = self.percorrer(&e.caminho, parar)?;
        // A lista vem de cima para baixo, então de trás para frente a pasta já está vazia.
        for (i, (_, e)) in tudo.iter().rev().enumerate() {
            ensure!(!parar.pedido(), Falha::Parado);
            um(&e.caminho, e.pasta() && e.elo.is_none())?;
            andou(i + 1);
        }
        um(&e.caminho, true)?;
        andou(tudo.len() + 1);
        Ok(())
    }
}

/// Um arquivo que some se ninguém o promoveu.
struct Provisorio(PathBuf);
impl Drop for Provisorio {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// O cancelamento continua sendo cancelamento, sem virar um erro com explicação.
fn com_motivo(e: anyhow::Error, texto: String) -> anyhow::Error {
    if parado(&e) { e } else { e.context(texto) }
}

pub fn parado(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Falha>() == Some(&Falha::Parado)
}

/// Este programa, mesmo que ele tenha sido atualizado enquanto estava aberto.
fn este_programa() -> PathBuf {
    // Nos testes, quem está rodando é o teste, que não sabe responder ao ssh.
    if cfg!(debug_assertions) && let Some(p) = std::env::var_os("CONDUIT_PROGRAMA") {
        return p.into();
    }
    let p = std::env::current_exe().unwrap_or_else(|_| "conduit".into());
    match p.to_str().and_then(|t| t.strip_suffix(" (deleted)")).map(PathBuf::from) {
        Some(novo) if novo.is_file() => novo,
        _ => p,
    }
}

/// Tira um servidor da lista de conhecidos.
fn esquecer(conhecidos: &Path, host: &str, porta: u16) -> Result<()> {
    let t = match fs::read_to_string(conhecidos) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let nome = if porta == 22 { host.trim().to_lowercase() } else { format!("[{}]:{porta}", host.trim().to_lowercase()) };
    let novo: String = t
        .lines()
        .filter_map(|l| {
            let (nomes, resto) = l.split_once(' ')?;
            let ficam: Vec<&str> = nomes.split(',').filter(|n| n.to_lowercase() != nome).collect();
            (!ficam.is_empty()).then(|| format!("{} {resto}\n", ficam.join(",")))
        })
        .collect();
    base::dados::gravar_bytes(conhecidos, novo.as_bytes())
}

fn ouvir_erros(mut r: impl BufRead, conversa: &Mutex<Conversa>) {
    let mut b = Vec::new();
    while r.read_until(b'\n', &mut b).is_ok_and(|n| n > 0) {
        let l = String::from_utf8_lossy(&b).trim_end().to_owned();
        b.clear();
        let mut c = conversa.lock().unwrap();
        match l.strip_prefix("debug1: ") {
            Some(d) => {
                if let Some(r) = d.strip_prefix("Server host key: ") {
                    c.digital = r.into();
                } else if let Some((_, r)) = d.split_once("remote software version ") {
                    c.programa = r.into();
                } else if let Some((_, r)) = d.split_once("Authentication succeeded (") {
                    c.como = r.trim_end_matches([')', '.']).into();
                }
            }
            None if l.starts_with("Authenticated to ") => {
                if let Some((_, r)) = l.split_once("using \"") {
                    c.como = r.split('"').next().unwrap_or_default().into();
                }
            }
            None if l.trim().is_empty() || l.starts_with("OpenSSH_") || l.starts_with("Transferred:") || l.starts_with("Bytes per second") || l.starts_with("** ") => {}
            None => {
                if c.linhas.len() > 80 {
                    c.linhas.pop_front();
                }
                c.linhas.push_back(l);
            }
        }
    }
}

/// O motivo, em português, a partir do que o `ssh` escreveu.
fn traduzir(linhas: &[String], p: &Perfil) -> Falha {
    let tudo = linhas.join("\n");
    let tem = |t: &str| tudo.contains(t);
    if tem("REMOTE HOST IDENTIFICATION HAS CHANGED") || (tem("Host key for") && tem("has changed")) {
        let digital = tudo.split_whitespace().find(|p| p.starts_with("SHA256:")).unwrap_or_default().trim_end_matches('.').to_owned();
        return Falha::ChaveTrocada { digital };
    }
    let depois = |marca: &str| tudo.split_once(marca).map(|(_, r)| r.lines().next().unwrap_or_default().trim().to_owned());
    let motivo = if tem("Could not resolve hostname") {
        format!("Não achei o endereço {}.", p.host)
    } else if tem("Connection refused") {
        format!("O servidor {} recusou a conexão na porta {}.", p.host, p.porta)
    } else if tem("timed out") {
        format!("O servidor {} não respondeu.", p.host)
    } else if tem("No route to host") || tem("Network is unreachable") {
        format!("Não há caminho de rede até {}.", p.host)
    } else if tem("UNPROTECTED PRIVATE KEY FILE") {
        "O arquivo da chave pode ser lido por outras pessoas deste computador, e o ssh não aceita. Deixe a leitura só para você, com chmod 600.".into()
    } else if tem("Load key") && (tem("invalid format") || tem("error in libcrypto")) {
        "Não reconheci o formato do arquivo da chave.".into()
    } else if tem("no matching") && tem("Their offer") {
        format!("Este servidor só oferece segurança antiga: {}. Se confia nele, ligue Aceitar servidor antigo.", depois("Their offer: ").unwrap_or_default())
    } else if tem("subsystem request failed") {
        "O servidor aceitou a entrada, mas não oferece SFTP.".into()
    } else if let Some(aceita) = depois("Permission denied (") {
        let aceita = aceita.trim_end_matches(['.', ')']).to_owned();
        let sem = |m: &str| !aceita.split(',').any(|a| a == m);
        match p.entrar {
            Entrar::Senha if sem("password") && sem("keyboard-interactive") => "Este servidor não aceita senha, só chave.".into(),
            Entrar::Senha => "O servidor recusou o usuário ou a senha.".into(),
            _ if sem("publickey") => "Este servidor não aceita chave, só senha.".into(),
            Entrar::Chave => "O servidor não aceitou esta chave para este usuário.".into(),
            Entrar::Agente => "O servidor não aceitou nenhuma das suas chaves.".into(),
        }
    } else if tem("Host key verification failed") {
        "A chave do servidor não foi confirmada.".into()
    } else if tem("Connection closed by") || tem("Connection reset by") || tem("kex_exchange_identification") {
        "O servidor fechou a conexão antes da hora.".into()
    } else if tem("Bad configuration option") || tem("Bad owner or permissions") {
        "O ssh não aceitou a configuração dele neste computador.".into()
    } else {
        "Não consegui conectar.".into()
    };
    Falha::Outra { motivo, detalhe: tudo }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn caminhos_e_nomes() {
        assert_eq!([arrumado("/a//b/../c/."), arrumado(""), juntar("/a", "b"), juntar("/a", "/b"), arrumado("/../..")], ["/a/c", "/", "/a/b", "/b", "/"]);
        assert_eq!([pai("/a/b/"), pai("/a"), pai("/"), nome_de("/a/b/"), nome_de("/")], ["/a", "/", "/", "b", ""]);
        let latin = de_bytes(b"a\xe7\xe3o \xc3\xa7.txt");
        assert_eq!((mostrar(&latin).as_str(), para_bytes(&latin).as_slice()), ("ação ç.txt", &b"a\xe7\xe3o \xc3\xa7.txt"[..]));
        let w = |n: &str| nome_local_em(n, true);
        assert_eq!([w(r"..\..\x.bat"), w("rel 12:30.csv"), w(".env"), w("nul .txt"), w("COM1"), w("com10"), w(" . "), w("a. ")], [".._.._x.bat", "rel 12_30.csv", ".env", "_nul .txt", "_COM1", "com10", "arquivo", "a"]);
        assert_eq!([nome_local_em("a:b", false), nome_local_em("..", false), nome_local_em("a/b", false)], ["a:b", "arquivo", "a_b"]);
        assert_eq!([permissoes(0o100644), permissoes(0o041777), permissoes(0o104755), permissoes(0o120777), permissoes(0)], ["-rw-r--r--", "drwxrwxrwt", "-rwsr-xr-x", "lrwxrwxrwx", ""]);
    }

    #[test]
    fn perguntas_do_ssh() {
        let q = entender("The authenticity of host '[127.0.0.1]:41 ([127.0.0.1]:41)' can't be established.\nED25519 key fingerprint is SHA256:abc/+x.\nThis key is not known by any other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ");
        assert_eq!(q, Pergunta::Confiar { tipo: "ED25519".into(), digital: "SHA256:abc/+x".into() });
        let q = entender("The authenticity of host 'h (1.1.1.1)' can't be established.\nRSA key fingerprint is: SHA256:abc\nThis key is not known by any other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ");
        assert_eq!(q, Pergunta::Confiar { tipo: "RSA".into(), digital: "SHA256:abc".into() });
        let de = |t: &str| if let Pergunta::Segredo { de, texto, .. } = entender(t) { (de, texto) } else { panic!() };
        assert_eq!(de("vini@h's password: "), (Segredo::Senha, "vini@h's password".into()));
        assert_eq!(de("(vini@h) Password: "), (Segredo::Senha, "Password".into()));
        assert_eq!(de("(vini@h) Verification code: "), (Segredo::Codigo, "Verification code".into()));
        assert_eq!(de("Enter passphrase for key '/a/b': ").0, Segredo::Frase);
    }

    #[test]
    fn perfil_vai_e_volta() {
        let m = serde_json::json!({"id": "sftp-1", "name": "Loja", "host": "h", "port": "2222", "user": "u", "auth": "chave", "keyFile": "/x", "root": "/r", "note": "fica"}).as_object().cloned().unwrap();
        let p = Perfil::ler(&m);
        assert_eq!((p.porta, p.entrar, p.rotulo().as_str(), p.problema().is_some()), (2222, Entrar::Chave, "u@h:2222", true));
        let v = p.escrever();
        assert_eq!((v["port"].as_u64(), v["note"].as_str(), v.contains_key("legacy")), (Some(2222), Some("fica"), false));
        assert_eq!(Perfil::ler(&serde_json::json!({"port": "x"}).as_object().cloned().unwrap()).porta, 0);
        assert!(Perfil { host: "-oProxyCommand=x".into(), usuario: "u".into(), ..Default::default() }.problema().is_some());
    }

    #[test]
    fn esquece_so_o_servidor_certo() {
        let p = std::env::temp_dir().join(format!("conduit-kh-{}", std::process::id()));
        fs::write(&p, "h ssh-rsa A\n[h]:2222 ssh-rsa B\nx,h ssh-ed25519 C\n").unwrap();
        esquecer(&p, "H", 22).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "[h]:2222 ssh-rsa B\nx ssh-ed25519 C\n");
        esquecer(&p, "h", 2222).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "x ssh-ed25519 C\n");
        fs::remove_file(p).unwrap();
    }

    /// Contra o servidor de verdade do OpenSSH, sem rede: a conversa vai direto pela entrada dele.
    #[cfg(unix)]
    #[test]
    fn com_o_servidor_do_openssh() {
        use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
        let Some(prog) = ["/usr/lib/ssh/sftp-server", "/usr/lib/openssh/sftp-server", "/usr/libexec/openssh/sftp-server"].into_iter().find(|p| Path::new(p).is_file()) else { return };
        let p = std::env::temp_dir().join(format!("conduit-sftp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(p.join("la/dentro/fundo")).unwrap();
        let la = p.join("la");
        let c = Conexao::por_comando(comando(prog)).unwrap();
        c.apresentar().unwrap();
        let r = la.to_str().unwrap();
        assert_eq!(c.inicio(r), r);
        assert!(c.0.bloco.load(Ordering::Relaxed) > BLOCO as u32 && c.espaco(r).unwrap().0 > 0);

        // Um arquivo grande vai e volta igual, com o progresso subindo até o tamanho certo.
        let muito: Vec<u8> = (0..20_000_003u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        fs::write(p.join("grande"), &muito).unwrap();
        let mut ultimo = 0;
        c.enviar(&p.join("grande"), &juntar(r, "grande"), &Parar::default(), &mut |n| ultimo = n).unwrap();
        assert!(ultimo == muito.len() as u64 && fs::read(la.join("grande")).unwrap() == muito);
        ultimo = 0;
        c.baixar(&juntar(r, "grande"), &p.join("volta/grande"), &Parar::default(), &mut |n| ultimo = n).unwrap();
        assert!(ultimo == muito.len() as u64 && fs::read(p.join("volta/grande")).unwrap() == muito);
        assert_eq!(fs::metadata(p.join("volta/grande")).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs(), fs::metadata(la.join("grande")).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs());

        // Trocar por cima guarda a permissão e respeita o atalho.
        fs::set_permissions(la.join("grande"), PermissionsExt::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink("grande", la.join("elo")).unwrap();
        std::os::unix::fs::symlink("dentro", la.join("elo-pasta")).unwrap();
        std::os::unix::fs::symlink("nada", la.join("quebrado")).unwrap();
        c.gravar(&juntar(r, "elo"), b"novo").unwrap();
        assert!(fs::symlink_metadata(la.join("elo")).unwrap().is_symlink());
        assert_eq!((fs::read(la.join("grande")).unwrap(), fs::metadata(la.join("grande")).unwrap().permissions().mode() & 0o777), (b"novo".to_vec(), 0o640));
        assert!(c.gravar(&juntar(r, "quebrado"), b"x").is_err() && c.gravar(&juntar(r, "dentro"), b"x").is_err());

        fs::write(la.join(std::ffi::OsStr::from_bytes(b"cora\xe7\xe3o")), "latin").unwrap();
        fs::write(la.join("vazio"), "").unwrap();
        let v = c.listar(r).unwrap();
        let e = |n: &str| v.iter().find(|e| mostrar(&e.nome) == n).unwrap_or_else(|| panic!("{n}: {v:?}"));
        assert!(e("elo-pasta").pasta() && e("elo-pasta").elo.as_deref() == Some("dentro") && e("quebrado").quebrado && !e("grande").dono.is_empty());
        assert_eq!((e("grande").permissoes().as_str(), e("grande").atributos.tamanho, v.len()), ("-rw-r-----", 4, 7));
        assert_eq!(c.espiar(&e("coração").caminho, 3).unwrap(), (b"lat".to_vec(), true));
        assert_eq!(c.espiar(&e("vazio").caminho, 3).unwrap(), (vec![], false));
        c.baixar(&e("vazio").caminho, &p.join("volta/vazio"), &Parar::default(), &mut |_| {}).unwrap();

        // Cancelar não deixa resto em lugar nenhum.
        let parar = Parar::default();
        let q = parar.clone();
        assert!(parado(&c.enviar(&p.join("grande"), &juntar(r, "outro"), &parar, &mut |_| q.agora()).unwrap_err()));
        fs::copy(p.join("grande"), la.join("maior")).unwrap();
        let parar = Parar::default();
        let q = parar.clone();
        assert!(parado(&c.baixar(&juntar(r, "maior"), &p.join("volta/maior"), &parar, &mut |_| q.agora()).unwrap_err()));
        let restos = |d: &Path| fs::read_dir(d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(PARCIAL)).count();
        assert_eq!((restos(&la), restos(&p.join("volta")), la.join("outro").exists()), (0, 0, false));

        // Arrumar.
        c.criar_pasta(&juntar(r, "nova")).unwrap();
        c.criar_arquivo(&juntar(r, "nova/a")).unwrap();
        assert!(c.criar_pasta(&juntar(r, "nova")).is_err() && c.criar_arquivo(&juntar(r, "nova/a")).is_err());
        assert!(c.renomear(&juntar(r, "nova/a"), &juntar(r, "vazio")).is_err());
        c.renomear(&juntar(r, "nova/a"), &juntar(r, "dentro/fundo/b")).unwrap();
        c.mudar_modo(&juntar(r, "dentro/fundo/b"), 0o600).unwrap();
        fs::write(la.join("dentro/c"), "c").unwrap();
        std::os::unix::fs::symlink(&p, la.join("dentro/fora")).unwrap();
        let mut n = 0;
        c.apagar(e("elo-pasta"), &Parar::default(), &mut |i| n = i).unwrap();
        assert!(n == 1 && la.join("dentro/c").is_file());
        c.apagar(e("dentro"), &Parar::default(), &mut |i| n = i).unwrap();
        assert!(n == 5 && !la.join("dentro").exists() && p.join("grande").is_file());

        // Várias ao mesmo tempo, na mesma conexão.
        thread::scope(|s| {
            for i in 0..6 {
                let (c, p) = (&c, &p);
                s.spawn(move || {
                    let (cima, baixo) = (juntar(r, &format!("p{i}")), p.join(format!("volta/p{i}")));
                    c.enviar(&p.join("grande"), &cima, &Parar::default(), &mut |_| {}).unwrap();
                    c.baixar(&cima, &baixo, &Parar::default(), &mut |_| {}).unwrap();
                    assert!(fs::metadata(baixo).unwrap().len() == 20_000_003);
                });
            }
        });
        assert!(format!("{:#}", c.listar("/nao/existe").unwrap_err()).ends_with("não existe"));
        assert!(c.aberta());
        c.fechar();
        assert!(!c.aberta() && c.listar(r).is_err());
        fs::remove_dir_all(p).unwrap();
    }
}
