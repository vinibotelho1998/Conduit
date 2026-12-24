//! Lê certificados e chaves: PEM, DER e PFX, inclusive os PFX antigos em 3DES e RC2, que é como
//! muita autoridade brasileira ainda entrega o A1.
use anyhow::{Context, Result, anyhow, bail, ensure};
use ring::{digest, hmac, pbkdf2};
use std::num::NonZeroU32;

/// Um pedaço de DER: a marca, o conteúdo e o pedaço inteiro como veio.
#[derive(Clone, Copy, Debug)]
pub struct Der<'a> {
    pub marca: u8,
    pub corpo: &'a [u8],
    pub cru: &'a [u8],
}

impl<'a> Der<'a> {
    /// Lê o primeiro pedaço e devolve o que sobrou depois dele.
    pub fn ler(b: &'a [u8]) -> Result<(Self, &'a [u8])> {
        Self::fundo(b, 0)
    }

    fn fundo(b: &'a [u8], nivel: u32) -> Result<(Self, &'a [u8])> {
        ensure!(nivel < 40, "estrutura funda demais");
        let (&marca, resto) = b.split_first().context("o arquivo acabou antes da hora")?;
        ensure!(marca & 0x1f != 0x1f, "marca que não conheço");
        let (&t, resto) = resto.split_first().context("o arquivo acabou antes da hora")?;
        let (tamanho, resto) = match t {
            0x80 => {
                // Sem tamanho: os filhos vêm até um par de zeros. Alguns programas gravam PFX assim.
                ensure!(marca & 0x20 != 0, "tamanho que não conheço");
                let mut r = resto;
                while !r.starts_with(&[0, 0]) {
                    r = Self::fundo(r, nivel + 1)?.1;
                }
                let n = resto.len() - r.len();
                return Ok((Self { marca, corpo: &resto[..n], cru: &b[..b.len() - r.len() + 2] }, &r[2..]));
            }
            t if t < 0x80 => (t as usize, resto),
            t => {
                let n = (t & 0x7f) as usize;
                ensure!(n <= 4 && resto.len() >= n, "tamanho que não conheço");
                (resto[..n].iter().fold(0, |a, b| a << 8 | *b as usize), &resto[n..])
            }
        };
        ensure!(resto.len() >= tamanho, "o arquivo acabou antes da hora");
        let (corpo, depois) = resto.split_at(tamanho);
        Ok((Self { marca, corpo, cru: &b[..b.len() - depois.len()] }, depois))
    }

    pub fn filhos(&self) -> Result<Vec<Der<'a>>> {
        let mut v = Vec::new();
        let mut r = self.corpo;
        while !r.is_empty() {
            let (d, resto) = Self::ler(r)?;
            v.push(d);
            r = resto;
        }
        Ok(v)
    }

    /// O conteúdo de um OCTET STRING, que pode vir em pedaços.
    fn bytes(&self) -> Result<Vec<u8>> {
        if self.marca & 0x20 == 0 {
            return Ok(self.corpo.to_vec());
        }
        let mut v = Vec::new();
        for f in self.filhos()? {
            v.extend(f.bytes()?);
        }
        Ok(v)
    }

    fn numero(&self) -> Result<u32> {
        ensure!(self.marca == 2 && self.corpo.len() <= 5, "esperava um número");
        Ok(self.corpo.iter().fold(0u32, |a, b| a << 8 | *b as u32))
    }

    fn oid(&self) -> String {
        let mut v: Vec<u64> = Vec::new();
        let mut n = 0u64;
        for b in self.corpo {
            n = n << 7 | (b & 0x7f) as u64;
            if b & 0x80 == 0 {
                if v.is_empty() {
                    let a = (n / 40).min(2);
                    v.extend([a, n - a * 40]);
                } else {
                    v.push(n);
                }
                n = 0;
            }
        }
        v.iter().map(u64::to_string).collect::<Vec<_>>().join(".")
    }

    fn texto(&self) -> String {
        match self.marca & 0x1f {
            // BMPString: UTF-16.
            0x1e => String::from_utf16_lossy(&self.corpo.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
            0x14 | 0x16 | 0x13 if std::str::from_utf8(self.corpo).is_err() => self.corpo.iter().map(|b| *b as char).collect(),
            _ => String::from_utf8_lossy(self.corpo).into_owned(),
        }
    }
}

trait Filho<'a> {
    fn em(&self, i: usize) -> Result<Der<'a>>;
}
impl<'a> Filho<'a> for Vec<Der<'a>> {
    fn em(&self, i: usize) -> Result<Der<'a>> {
        self.get(i).copied().context("falta um campo")
    }
}

/// Certificados em DER, do dono até quem assinou, e a chave em PKCS8, PKCS1 ou SEC1.
#[derive(Clone, Debug, Default)]
pub struct Identidade {
    pub cadeia: Vec<Vec<u8>>,
    pub chave: Option<Chave>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Chave {
    Pkcs8(Vec<u8>),
    Pkcs1(Vec<u8>),
    Sec1(Vec<u8>),
}

/// Senha errada merece uma frase própria, e não a mesma de arquivo estragado.
#[derive(Debug)]
pub struct SenhaErrada;
impl std::fmt::Display for SenhaErrada {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a senha do certificado não confere")
    }
}
impl std::error::Error for SenhaErrada {}

/// Lê um PFX, um PEM ou um DER solto, sem depender da extensão.
pub fn ler(bytes: &[u8], senha: &str) -> Result<Identidade> {
    if bytes.windows(11).any(|j| j == b"-----BEGIN ") {
        return ler_pem(&String::from_utf8_lossy(bytes), senha);
    }
    let (d, _) = Der::ler(bytes).context("não é um certificado que eu conheça")?;
    let f = d.filhos().context("não é um certificado que eu conheça")?;
    if f.first().is_some_and(|x| x.marca == 2 && x.corpo == [3]) {
        return ler_pfx(&f, senha);
    }
    ensure!(f.len() == 3 && f[0].marca == 0x30, "não é um certificado que eu conheça");
    Ok(Identidade { cadeia: vec![d.cru.to_vec()], chave: None })
}

fn ler_pem(t: &str, senha: &str) -> Result<Identidade> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut id = Identidade::default();
    let mut resto = t;
    while let Some(i) = resto.find("-----BEGIN ") {
        let dentro = &resto[i + 11..];
        let fim = dentro.find("-----").context("PEM cortado")?;
        let nome = &dentro[..fim];
        let corpo = &dentro[fim + 5..];
        let fecho = format!("-----END {nome}-----");
        let f = corpo.find(&fecho).with_context(|| format!("PEM sem o fim de {nome}"))?;
        resto = &corpo[f + fecho.len()..];
        let miolo = &corpo[..f];
        ensure!(!miolo.contains("Proc-Type: 4,ENCRYPTED"), "esta chave PEM usa a cifra antiga do OpenSSL. Converta com openssl pkcs8 -topk8");
        let limpo: String = miolo.chars().filter(|c| !c.is_whitespace()).collect();
        let der = STANDARD.decode(limpo).with_context(|| format!("{nome} com base64 inválido"))?;
        match nome {
            "CERTIFICATE" | "X509 CERTIFICATE" | "TRUSTED CERTIFICATE" => id.cadeia.push(Der::ler(&der)?.0.cru.to_vec()),
            "PRIVATE KEY" => id.chave = Some(Chave::Pkcs8(der)),
            "RSA PRIVATE KEY" => id.chave = Some(Chave::Pkcs1(der)),
            "EC PRIVATE KEY" => id.chave = Some(Chave::Sec1(der)),
            "ENCRYPTED PRIVATE KEY" => id.chave = Some(Chave::Pkcs8(chave_cifrada(Der::ler(&der)?.0, senha)?)),
            _ => {}
        }
    }
    ensure!(!id.cadeia.is_empty() || id.chave.is_some(), "nenhum certificado dentro do arquivo");
    Ok(id)
}

fn chave_cifrada(d: Der, senha: &str) -> Result<Vec<u8>> {
    let f = d.filhos()?;
    let claro = decifrar(f.em(0)?, &f.em(1)?.bytes()?, senha)?;
    // O recheio pode bater por acaso com a senha errada. A chave tem que ser uma sequência inteira.
    Der::ler(&claro).ok().filter(|(d, _)| d.marca == 0x30 && d.filhos().is_ok_and(|f| f.len() >= 3)).map(|(d, _)| d.cru.to_vec()).ok_or_else(|| SenhaErrada.into())
}

const DADOS: &str = "1.2.840.113549.1.7.1";
const DADOS_CIFRADOS: &str = "1.2.840.113549.1.7.6";

fn ler_pfx(f: &Vec<Der>, senha: &str) -> Result<Identidade> {
    let auth = f.em(1)?.filhos()?;
    ensure!(auth.em(0)?.oid() == DADOS, "este PFX é assinado por chave pública, um tipo que não leio");
    let conteudo = auth.em(1)?.filhos()?.em(0)?.bytes()?;
    if let Some(mac) = f.get(2) {
        conferir_mac(*mac, &conteudo, senha)?;
    }
    let mut chaves: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
    let mut certs: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
    for info in Der::ler(&conteudo)?.0.filhos()? {
        let i = info.filhos()?;
        let dentro = i.em(1)?.filhos()?.em(0)?;
        let bolsas = match i.em(0)?.oid().as_str() {
            DADOS => dentro.bytes()?,
            DADOS_CIFRADOS => {
                let e = dentro.filhos()?.em(1)?.filhos()?;
                decifrar(e.em(1)?, &e.em(2)?.bytes()?, senha)?
            }
            o => bail!("parte de tipo {o}, que não leio"),
        };
        ler_bolsas(Der::ler(&bolsas).map_err(|_| SenhaErrada)?.0, senha, &mut chaves, &mut certs, 0)?;
    }
    ensure!(!certs.is_empty(), "o PFX não tem certificado");
    let Some((chave, id)) = chaves.into_iter().next() else { bail!("o PFX não tem a chave privada") };
    // O dono da chave vem primeiro. Sem a marca, vale o que tem a mesma chave pública.
    let dono = certs.iter().position(|(_, c)| id.is_some() && *c == id).or_else(|| certs.iter().position(|(c, _)| combina(c, &chave))).unwrap_or(0);
    let dono = certs.remove(dono).0;
    let mut cadeia = vec![dono];
    // Cada um seguido de quem o assinou.
    while let Some(i) = certs.iter().position(|(c, _)| nomes(c).zip(nomes(cadeia.last().unwrap())).is_some_and(|(c, ultimo)| c.0 == ultimo.1)) {
        cadeia.push(certs.remove(i).0);
    }
    cadeia.extend(certs.into_iter().map(|c| c.0));
    Ok(Identidade { cadeia, chave: Some(Chave::Pkcs8(chave)) })
}

type Bolsa = (Vec<u8>, Option<Vec<u8>>);

fn ler_bolsas(seq: Der, senha: &str, chaves: &mut Vec<Bolsa>, certs: &mut Vec<Bolsa>, nivel: u8) -> Result<()> {
    ensure!(nivel < 6, "bolsas demais");
    for b in seq.filhos()? {
        let f = b.filhos()?;
        let valor = f.em(1)?.filhos()?.em(0)?;
        // localKeyId: liga a chave ao certificado dela.
        let mut id = None;
        for a in f.get(2).map(|a| a.filhos()).transpose()?.unwrap_or_default() {
            let a = a.filhos()?;
            if a.em(0)?.oid() == "1.2.840.113549.1.9.21" {
                id = Some(a.em(1)?.corpo.to_vec());
            }
        }
        match f.em(0)?.oid().strip_prefix("1.2.840.113549.1.12.10.1.") {
            Some("1") => chaves.push((valor.cru.to_vec(), id)),
            Some("2") => chaves.push((chave_cifrada(valor, senha)?, id)),
            Some("3") => {
                let c = valor.filhos()?;
                if c.em(0)?.oid() == "1.2.840.113549.1.9.22.1" {
                    certs.push((c.em(1)?.filhos()?.em(0)?.bytes()?, id));
                }
            }
            Some("6") => ler_bolsas(valor, senha, chaves, certs, nivel + 1)?,
            _ => {}
        }
    }
    Ok(())
}

/// O dono e o emissor, como vieram.
fn nomes(cert: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let t = campos(cert).ok()?;
    Some((t.get(4)?.cru.to_vec(), t.get(2)?.cru.to_vec()))
}

/// Os campos de dentro do certificado, sem a versão, que é opcional.
fn campos(cert: &[u8]) -> Result<Vec<Der<'_>>> {
    let mut t = Der::ler(cert)?.0.filhos()?.em(0)?.filhos()?;
    if t.em(0)?.marca == 0xa0 {
        t.remove(0);
    }
    Ok(t)
}

/// Se a chave privada RSA é a deste certificado: o módulo aparece nos dois.
fn combina(cert: &[u8], chave: &[u8]) -> bool {
    let modulo = || -> Result<Vec<u8>> {
        let rsa = Der::ler(chave)?.0.filhos()?.em(2)?.bytes()?;
        Ok(Der::ler(&rsa)?.0.filhos()?.em(1)?.corpo.to_vec())
    };
    modulo().is_ok_and(|m| m.len() > 60 && cert.windows(m.len()).any(|j| j == m))
}

fn resumo(oid: &str) -> Result<&'static digest::Algorithm> {
    Ok(match oid {
        "1.3.14.3.2.26" => &digest::SHA1_FOR_LEGACY_USE_ONLY,
        "2.16.840.1.101.3.4.2.1" => &digest::SHA256,
        "2.16.840.1.101.3.4.2.2" => &digest::SHA384,
        "2.16.840.1.101.3.4.2.3" => &digest::SHA512,
        o => bail!("resumo {o}, que não conheço"),
    })
}

fn conferir_mac(mac: Der, conteudo: &[u8], senha: &str) -> Result<()> {
    let f = mac.filhos()?;
    let d = f.em(0)?.filhos()?;
    let oid = d.em(0)?.filhos()?.em(0)?.oid();
    if oid == "1.2.840.113549.1.5.14" {
        return Ok(()); // PBMAC1: a senha errada aparece na hora de decifrar.
    }
    let alg = resumo(&oid)?;
    let (esperado, sal) = (d.em(1)?.bytes()?, f.em(1)?.bytes()?);
    let voltas = f.get(2).map_or(Ok(1), Der::numero)?;
    let bate = |s: &[u8]| {
        let k = derivar(alg, s, &sal, voltas, 3, alg.output_len());
        let tipo = [hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, hmac::HMAC_SHA256, hmac::HMAC_SHA384, hmac::HMAC_SHA512].into_iter().find(|h| h.digest_algorithm() == alg);
        tipo.is_some_and(|h| hmac::verify(&hmac::Key::new(h, &k), conteudo, &esperado).is_ok())
    };
    ensure!(bate(&senha_larga(senha)) || (senha.is_empty() && bate(&[])), SenhaErrada);
    Ok(())
}

/// A senha como o PKCS12 quer: UTF-16 com zero no fim.
fn senha_larga(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect()
}

/// Deriva chave, IV ou MAC da senha, do jeito do PKCS12.
fn derivar(alg: &'static digest::Algorithm, senha: &[u8], sal: &[u8], voltas: u32, para: u8, quantos: usize) -> Vec<u8> {
    let v = alg.block_len();
    let encher = |b: &[u8]| -> Vec<u8> { if b.is_empty() { Vec::new() } else { b.iter().copied().cycle().take(b.len().div_ceil(v) * v).collect() } };
    let mut i = [encher(sal), encher(senha)].concat();
    let mut saida = Vec::new();
    while saida.len() < quantos {
        let mut a = digest::digest(alg, &[&vec![para; v][..], &i].concat());
        for _ in 1..voltas {
            a = digest::digest(alg, a.as_ref());
        }
        saida.extend_from_slice(a.as_ref());
        let b: Vec<u8> = a.as_ref().iter().copied().cycle().take(v).collect();
        for bloco in i.chunks_mut(v) {
            let mut sobe = 1u16;
            for (x, y) in bloco.iter_mut().zip(&b).rev() {
                sobe += *x as u16 + *y as u16;
                *x = sobe as u8;
                sobe >>= 8;
            }
        }
    }
    saida.truncate(quantos);
    saida
}

fn decifrar(alg: Der, dados: &[u8], senha: &str) -> Result<Vec<u8>> {
    let f = alg.filhos()?;
    let oid = f.em(0)?.oid();
    let p = f.em(1)?.filhos()?;
    if let Some(tipo) = oid.strip_prefix("1.2.840.113549.1.12.1.") {
        let (sal, voltas) = (p.em(0)?.bytes()?, p.em(1)?.numero()?);
        let tentar = |s: &[u8]| {
            let k = |para, n| derivar(&digest::SHA1_FOR_LEGACY_USE_ONLY, s, &sal, voltas, para, n);
            let iv = k(2, 8);
            match tipo {
                "3" => cbc(dados, &iv, |b| des3(&k(1, 24), b)),
                "4" => {
                    let c = k(1, 16);
                    cbc(dados, &iv, |b| des3(&[&c[..], &c[..8]].concat(), b))
                }
                "5" => cbc(dados, &iv, |b| Rc2::nova(&k(1, 16), 128).abrir(b)),
                "6" => cbc(dados, &iv, |b| Rc2::nova(&k(1, 5), 40).abrir(b)),
                _ => Err(anyhow!("cifra RC4, que não leio")),
            }
        };
        let r = tentar(&senha_larga(senha));
        return if r.is_err() && senha.is_empty() { tentar(&[]) } else { r };
    }
    ensure!(oid == "1.2.840.113549.1.5.13", "cifra {oid}, que não conheço");
    let kdf = p.em(0)?.filhos()?;
    ensure!(kdf.em(0)?.oid() == "1.2.840.113549.1.5.12", "a chave deste arquivo usa scrypt, que não leio");
    let k = kdf.em(1)?.filhos()?;
    let (sal, voltas) = (k.em(0)?.bytes()?, k.em(1)?.numero()?);
    let prf = k.iter().skip(2).find(|d| d.marca == 0x30).map(|d| anyhow::Ok(d.filhos()?.em(0)?.oid())).transpose()?;
    let prf = match prf.as_deref() {
        None | Some("1.2.840.113549.2.7") => pbkdf2::PBKDF2_HMAC_SHA1,
        Some("1.2.840.113549.2.9") => pbkdf2::PBKDF2_HMAC_SHA256,
        Some("1.2.840.113549.2.10") => pbkdf2::PBKDF2_HMAC_SHA384,
        Some("1.2.840.113549.2.11") => pbkdf2::PBKDF2_HMAC_SHA512,
        Some(o) => bail!("derivação {o}, que não conheço"),
    };
    let c = p.em(1)?.filhos()?;
    let iv = c.em(1)?.bytes()?;
    let chave = |n: usize| -> Result<Vec<u8>> {
        let mut v = vec![0; n];
        pbkdf2::derive(prf, NonZeroU32::new(voltas).context("zero voltas")?, &sal, senha.as_bytes(), &mut v);
        Ok(v)
    };
    use aes::cipher::{Array, BlockCipherDecrypt, KeyInit};
    macro_rules! aes {
        ($t:ty, $n:expr) => {{
            let c = <$t>::new_from_slice(&chave($n)?).map_err(|_| anyhow!("chave inválida"))?;
            cbc(dados, &iv, |b| {
                let mut x = Array::try_from(b).map_err(|_| anyhow!("bloco inválido"))?;
                c.decrypt_block(&mut x);
                Ok(x.to_vec())
            })
        }};
    }
    match c.em(0)?.oid().as_str() {
        "2.16.840.1.101.3.4.1.2" => aes!(aes::Aes128, 16),
        "2.16.840.1.101.3.4.1.22" => aes!(aes::Aes192, 24),
        "2.16.840.1.101.3.4.1.42" => aes!(aes::Aes256, 32),
        "1.2.840.113549.3.7" => {
            let k = chave(24)?;
            cbc(dados, &iv, |b| des3(&k, b))
        }
        o => bail!("cifra {o}, que não conheço"),
    }
}

/// CBC com o recheio do PKCS7. Recheio errado quase sempre é senha errada.
fn cbc(dados: &[u8], iv: &[u8], abrir: impl Fn(&[u8]) -> Result<Vec<u8>>) -> Result<Vec<u8>> {
    let n = iv.len();
    ensure!(n >= 8 && !dados.is_empty() && dados.len().is_multiple_of(n), "conteúdo cifrado com tamanho errado");
    let mut v = Vec::with_capacity(dados.len());
    let mut antes = iv;
    for b in dados.chunks(n) {
        v.extend(abrir(b)?.iter().zip(antes).map(|(a, b)| a ^ b));
        antes = b;
    }
    let r = *v.last().unwrap() as usize;
    ensure!(r >= 1 && r <= n && v[v.len() - r..].iter().all(|b| *b as usize == r), SenhaErrada);
    v.truncate(v.len() - r);
    Ok(v)
}

fn des3(chave: &[u8], b: &[u8]) -> Result<Vec<u8>> {
    let mut x = u64::from_be_bytes(b.try_into()?);
    for (i, decifra) in [(2, true), (1, false), (0, true)] {
        x = des(u64::from_be_bytes(chave[i * 8..i * 8 + 8].try_into()?), x, decifra);
    }
    Ok(x.to_be_bytes().to_vec())
}

/// Troca bits de lugar. A tabela conta a partir de 1, do bit mais alto.
fn trocar(x: u64, de: u32, tabela: &[u8]) -> u64 {
    tabela.iter().fold(0, |a, t| a << 1 | (x >> (de - *t as u32)) & 1)
}

#[rustfmt::skip]
mod tabelas {
    pub const IP: [u8; 64] = [58,50,42,34,26,18,10,2,60,52,44,36,28,20,12,4,62,54,46,38,30,22,14,6,64,56,48,40,32,24,16,8,57,49,41,33,25,17,9,1,59,51,43,35,27,19,11,3,61,53,45,37,29,21,13,5,63,55,47,39,31,23,15,7];
    pub const FP: [u8; 64] = [40,8,48,16,56,24,64,32,39,7,47,15,55,23,63,31,38,6,46,14,54,22,62,30,37,5,45,13,53,21,61,29,36,4,44,12,52,20,60,28,35,3,43,11,51,19,59,27,34,2,42,10,50,18,58,26,33,1,41,9,49,17,57,25];
    pub const E: [u8; 48] = [32,1,2,3,4,5,4,5,6,7,8,9,8,9,10,11,12,13,12,13,14,15,16,17,16,17,18,19,20,21,20,21,22,23,24,25,24,25,26,27,28,29,28,29,30,31,32,1];
    pub const P: [u8; 32] = [16,7,20,21,29,12,28,17,1,15,23,26,5,18,31,10,2,8,24,14,32,27,3,9,19,13,30,6,22,11,4,25];
    pub const PC1: [u8; 56] = [57,49,41,33,25,17,9,1,58,50,42,34,26,18,10,2,59,51,43,35,27,19,11,3,60,52,44,36,63,55,47,39,31,23,15,7,62,54,46,38,30,22,14,6,61,53,45,37,29,21,13,5,28,20,12,4];
    pub const PC2: [u8; 48] = [14,17,11,24,1,5,3,28,15,6,21,10,23,19,12,4,26,8,16,7,27,20,13,2,41,52,31,37,47,55,30,40,51,45,33,48,44,49,39,56,34,53,46,42,50,36,29,32];
    pub const GIROS: [u32; 16] = [1,1,2,2,2,2,2,2,1,2,2,2,2,2,2,1];
    pub const S: [[u8; 64]; 8] = [
        [14,4,13,1,2,15,11,8,3,10,6,12,5,9,0,7,0,15,7,4,14,2,13,1,10,6,12,11,9,5,3,8,4,1,14,8,13,6,2,11,15,12,9,7,3,10,5,0,15,12,8,2,4,9,1,7,5,11,3,14,10,0,6,13],
        [15,1,8,14,6,11,3,4,9,7,2,13,12,0,5,10,3,13,4,7,15,2,8,14,12,0,1,10,6,9,11,5,0,14,7,11,10,4,13,1,5,8,12,6,9,3,2,15,13,8,10,1,3,15,4,2,11,6,7,12,0,5,14,9],
        [10,0,9,14,6,3,15,5,1,13,12,7,11,4,2,8,13,7,0,9,3,4,6,10,2,8,5,14,12,11,15,1,13,6,4,9,8,15,3,0,11,1,2,12,5,10,14,7,1,10,13,0,6,9,8,7,4,15,14,3,11,5,2,12],
        [7,13,14,3,0,6,9,10,1,2,8,5,11,12,4,15,13,8,11,5,6,15,0,3,4,7,2,12,1,10,14,9,10,6,9,0,12,11,7,13,15,1,3,14,5,2,8,4,3,15,0,6,10,1,13,8,9,4,5,11,12,7,2,14],
        [2,12,4,1,7,10,11,6,8,5,3,15,13,0,14,9,14,11,2,12,4,7,13,1,5,0,15,10,3,9,8,6,4,2,1,11,10,13,7,8,15,9,12,5,6,3,0,14,11,8,12,7,1,14,2,13,6,15,0,9,10,4,5,3],
        [12,1,10,15,9,2,6,8,0,13,3,4,14,7,5,11,10,15,4,2,7,12,9,5,6,1,13,14,0,11,3,8,9,14,15,5,2,8,12,3,7,0,4,10,1,13,11,6,4,3,2,12,9,5,15,10,11,14,1,7,6,0,8,13],
        [4,11,2,14,15,0,8,13,3,12,9,7,5,10,6,1,13,0,11,7,4,9,1,10,14,3,5,12,2,15,8,6,1,4,11,13,12,3,7,14,10,15,6,8,0,5,9,2,6,11,13,8,1,4,10,7,9,5,0,15,14,2,3,12],
        [13,2,8,4,6,15,11,1,10,9,3,14,5,0,12,7,1,15,13,8,10,3,7,4,12,5,6,11,0,14,9,2,7,11,4,1,9,12,14,2,0,6,10,13,15,3,5,8,2,1,14,7,4,10,8,13,15,12,9,0,3,5,6,11],
    ];
    pub const PI: [u8; 256] = [217,120,249,196,25,221,181,237,40,233,253,121,74,160,216,157,198,126,55,131,43,118,83,142,98,76,100,136,68,139,251,162,23,154,89,245,135,179,79,19,97,69,109,141,9,129,125,50,189,143,64,235,134,183,123,11,240,149,33,34,92,107,78,130,84,214,101,147,206,96,178,28,115,86,192,20,167,140,241,220,18,117,202,31,59,190,228,209,66,61,212,48,163,60,182,38,111,191,14,218,70,105,7,87,39,242,29,155,188,148,67,3,248,17,199,246,144,239,62,231,6,195,213,47,200,102,30,215,8,232,234,222,128,82,238,247,132,170,114,172,53,77,106,42,150,26,210,113,90,21,73,116,75,159,208,94,4,24,164,236,194,224,65,110,15,81,203,204,36,145,175,80,161,244,112,57,153,124,58,133,35,184,180,122,252,2,54,91,37,85,151,49,45,93,250,152,227,138,146,174,5,223,41,16,103,108,186,201,211,0,230,207,225,158,168,44,99,22,1,63,88,226,137,169,13,56,52,27,171,51,255,176,187,72,12,95,185,177,205,46,197,243,219,71,229,165,156,119,10,166,32,104,254,127,193,173];
}

fn des(chave: u64, bloco: u64, decifra: bool) -> u64 {
    use tabelas::*;
    let k = trocar(chave, 64, &PC1);
    let (mut c, mut d) = ((k >> 28) as u32, k as u32 & 0xfff_ffff);
    let gira = |x: u32, n: u32| (x << n | x >> (28 - n)) & 0xfff_ffff;
    let mut chaves = [0u64; 16];
    for (i, n) in GIROS.iter().enumerate() {
        (c, d) = (gira(c, *n), gira(d, *n));
        chaves[i] = trocar((c as u64) << 28 | d as u64, 56, &PC2);
    }
    if decifra {
        chaves.reverse();
    }
    let x = trocar(bloco, 64, &IP);
    let (mut l, mut r) = ((x >> 32) as u32, x as u32);
    for k in chaves {
        let e = trocar(r as u64, 32, &E) ^ k;
        let s = (0..8).fold(0u32, |a, i| {
            let b = (e >> (42 - 6 * i)) as usize & 0x3f;
            a << 4 | S[i][(b & 0x20) | (b & 1) << 4 | (b >> 1) & 0xf] as u32
        });
        (l, r) = (r, l ^ trocar(s as u64, 32, &P) as u32);
    }
    trocar((r as u64) << 32 | l as u64, 64, &FP)
}

struct Rc2([u16; 64]);

impl Rc2 {
    fn nova(chave: &[u8], bits: usize) -> Self {
        use tabelas::PI;
        let mut l = [0u8; 128];
        l[..chave.len()].copy_from_slice(chave);
        for i in chave.len()..128 {
            l[i] = PI[l[i - 1].wrapping_add(l[i - chave.len()]) as usize];
        }
        let t8 = bits.div_ceil(8);
        l[128 - t8] = PI[(l[128 - t8] & (255u16 >> (8 * t8 - bits)) as u8) as usize];
        for i in (0..128 - t8).rev() {
            l[i] = PI[(l[i + 1] ^ l[i + t8]) as usize];
        }
        Self(std::array::from_fn(|i| u16::from_le_bytes([l[2 * i], l[2 * i + 1]])))
    }

    fn abrir(&self, b: &[u8]) -> Result<Vec<u8>> {
        ensure!(b.len() == 8, "bloco inválido");
        let mut r: [u16; 4] = std::array::from_fn(|i| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]));
        let mut j = 64;
        for volta in 0..16 {
            for i in (0..4).rev() {
                j -= 1;
                let (a, b, c) = (r[(i + 3) % 4], r[(i + 2) % 4], r[(i + 1) % 4]);
                r[i] = r[i].rotate_right([1, 2, 3, 5][i]).wrapping_sub(self.0[j]).wrapping_sub(a & b).wrapping_sub(!a & c);
            }
            if volta == 4 || volta == 10 {
                for i in (0..4).rev() {
                    r[i] = r[i].wrapping_sub(self.0[(r[(i + 3) % 4] & 63) as usize]);
                }
            }
        }
        Ok(r.iter().flat_map(|x| x.to_le_bytes()).collect())
    }
}

/// O que dá para mostrar de um certificado.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ficha {
    pub dono: Vec<(String, String)>,
    pub emissor: Vec<(String, String)>,
    pub de: i64,
    pub ate: i64,
    pub nomes: Vec<String>,
    pub serie: String,
    pub digital: String,
}

impl Ficha {
    pub fn nome(&self) -> &str {
        nome_de(&self.dono)
    }
    pub fn quem_assinou(&self) -> &str {
        nome_de(&self.emissor)
    }
    /// Dias até vencer. Negativo se já venceu.
    pub fn dias(&self) -> i64 {
        (self.ate - chrono::Utc::now().timestamp()).div_euclid(86400)
    }
}

fn nome_de(v: &[(String, String)]) -> &str {
    ["CN", "O", "OU"].iter().find_map(|k| v.iter().rev().find(|(n, _)| n == k)).or(v.last()).map_or("sem nome", |(_, v)| v)
}

pub fn ficha(cert: &[u8]) -> Result<Ficha> {
    let t = campos(cert)?;
    let nome = |d: Der| -> Result<Vec<(String, String)>> {
        let mut v = Vec::new();
        for conjunto in d.filhos()? {
            for par in conjunto.filhos()? {
                let p = par.filhos()?;
                let oid = p.em(0)?.oid();
                let curto = match oid.as_str() {
                    "2.5.4.3" => "CN",
                    "2.5.4.6" => "C",
                    "2.5.4.7" => "L",
                    "2.5.4.8" => "ST",
                    "2.5.4.10" => "O",
                    "2.5.4.11" => "OU",
                    "2.5.4.5" => "serialNumber",
                    "1.2.840.113549.1.9.1" => "E",
                    o => o,
                };
                v.push((curto.to_owned(), p.em(1)?.texto()));
            }
        }
        Ok(v)
    };
    let validade = t.em(3)?.filhos()?;
    let mut nomes = Vec::new();
    for ext in t.iter().filter(|d| d.marca == 0xa3) {
        for e in ext.filhos()?.em(0)?.filhos()? {
            let e = e.filhos()?;
            if e.em(0)?.oid() == "2.5.29.17" {
                let dentro = e.last().context("extensão vazia")?.bytes()?;
                for n in Der::ler(&dentro)?.0.filhos()? {
                    match (n.marca, n.corpo.len()) {
                        (0x82 | 0x81, _) => nomes.push(n.corpo.iter().map(|b| *b as char).collect()),
                        (0x87, 4) => nomes.push(std::net::Ipv4Addr::from(<[u8; 4]>::try_from(n.corpo)?).to_string()),
                        (0x87, 16) => nomes.push(std::net::Ipv6Addr::from(<[u8; 16]>::try_from(n.corpo)?).to_string()),
                        _ => {}
                    }
                }
            }
        }
    }
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
    Ok(Ficha {
        dono: nome(t.em(4)?)?,
        emissor: nome(t.em(2)?)?,
        de: quando(validade.em(0)?)?,
        ate: quando(validade.em(1)?)?,
        nomes,
        serie: hex(t.em(0)?.corpo),
        digital: hex(digest::digest(&digest::SHA256, cert).as_ref()),
    })
}

fn quando(d: Der) -> Result<i64> {
    let t = d.texto();
    // UTCTime traz o ano com dois dígitos: até 49 é deste século.
    let t = if d.marca == 0x17 { format!("{}{t}", if t.get(..2).is_some_and(|a| a < "50") { "20" } else { "19" }) } else { t };
    Ok(chrono::NaiveDateTime::parse_from_str(t.trim_end_matches('Z'), "%Y%m%d%H%M%S").with_context(|| format!("data {t} inválida"))?.and_utc().timestamp())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn cifras_antigas() {
        // Vetores conhecidos do DES e do RC2, da RFC 2268.
        assert_eq!(des(0x133457799BBCDFF1, 0x85E813540F0AB405, true), 0x0123456789ABCDEF);
        assert_eq!(des(0x133457799BBCDFF1, 0x0123456789ABCDEF, false), 0x85E813540F0AB405);
        let h = |t: &str| (0..t.len() / 2).map(|i| u8::from_str_radix(&t[2 * i..2 * i + 2], 16).unwrap()).collect::<Vec<_>>();
        assert_eq!(Rc2::nova(&h("0000000000000000"), 63).abrir(&h("ebb773f993278eff")).unwrap(), h("0000000000000000"));
        assert_eq!(Rc2::nova(&h("88bca90e90875a7f0f79c384627bafb2"), 128).abrir(&h("2269552ab0f85ca6")).unwrap(), h("0000000000000000"));
    }

    #[test]
    fn lixo_nao_derruba() {
        for b in [&b""[..], b"0", b"\x30\x84\xff\xff\xff\xff", b"\x30\x80\x30\x80\x30\x80", b"-----BEGIN X", b"-----BEGIN CERTIFICATE-----\n!!\n-----END CERTIFICATE-----"] {
            assert!(ler(b, "").is_err());
        }
        let fundo = [0x30u8, 0x80].repeat(100_000);
        assert!(ler(&fundo, "").is_err());
    }
}
