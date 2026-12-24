//! O que já foi enviado. Uma linha de JSON por envio, num arquivo por dia, no formato do Conduit 1.
//!
//! O arquivo do dia é a verdade. Ao lado fica `indice.jsonl`, só com o resumo de cada envio, que
//! dura mais que o corpo e se refaz sozinho a partir dos dias.
//!
//! O que entra aqui já passou pelo redator: o valor de um segredo volta a ser `{{nome}}`.
use super::{
    envio::{Preparado, Resultado},
    http::{self, Headers},
    modelo::{self, Corpo, Linha, Modo, Request},
    variaveis::esconder,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const TETO_PEDIDO: usize = 256 << 10;
const TETO_RESPOSTA: usize = 1 << 20;
/// Dias que o corpo fica, se o conjunto não passar do tamanho.
const DIAS_CORPO: i64 = 30;
const TAMANHO_CORPOS: u64 = 256 << 20;
const DIAS_RESUMO: i64 = 180;

/// Headers que levam o id de correlação, para achar um envio pelo id que o outro lado anotou.
const RASTRO: [&str; 9] = ["x-request-id", "x-correlation-id", "x-correlationid", "x-transaction-id", "x-trace-id", "x-amzn-trace-id", "x-b3-traceid", "traceparent", "request-id"];
/// Sempre mascarados, mesmo que nenhuma variável secreta tenha passado por eles.
const MASCARAR: [&str; 12] = ["authorization", "proxy-authorization", "cookie", "set-cookie", "x-api-key", "apikey", "api-key", "client_secret", "client-secret", "password", "senha", "x-auth-token"];

/// Uma linha da lista.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resumo {
    pub id: String,
    /// Milissegundos desde 1970.
    #[serde(rename = "q")]
    pub quando: i64,
    #[serde(rename = "d")]
    pub dia: String,
    #[serde(rename = "l")]
    lugar: u64,
    #[serde(rename = "r")]
    pub request: String,
    #[serde(rename = "c")]
    pub caminho: String,
    #[serde(rename = "n")]
    pub nome: String,
    #[serde(rename = "a")]
    pub ambiente: String,
    #[serde(rename = "m")]
    pub metodo: String,
    #[serde(rename = "u")]
    pub url: String,
    #[serde(rename = "s")]
    pub status: u16,
    pub ok: bool,
    #[serde(rename = "e")]
    pub erro: String,
    #[serde(rename = "t")]
    pub ms: u64,
    #[serde(rename = "b")]
    pub bytes: u64,
    #[serde(rename = "x")]
    pub rastro: String,
}

impl Resumo {
    fn da_linha(v: &Value, dia: &str, lugar: u64) -> Option<Self> {
        let id = v["id"].as_str().filter(|i| !i.is_empty())?.to_owned();
        let t = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let (p, r) = (&v["request"], &v["response"]);
        // O id começa com o relógio em hexadecimal. Vale mais que o texto, que só tem segundos.
        let do_texto = || chrono::NaiveDateTime::parse_from_str(&t(&v["ts"]), "%Y-%m-%dT%H:%M:%S").ok()?.and_local_timezone(chrono::Local).earliest().map(|d| d.timestamp_millis());
        let do_id = id.get(..id.len().saturating_sub(4)).and_then(|h| i64::from_str_radix(h, 16).ok()).filter(|n| (1_500_000_000_000..4_000_000_000_000).contains(n));
        Some(Self {
            quando: do_id.or_else(do_texto).unwrap_or(0),
            dia: dia.into(),
            lugar,
            request: t(&v["requestId"]),
            caminho: t(&v["requestPath"]),
            nome: t(&v["name"]),
            ambiente: t(&v["env"]),
            metodo: t(&p["method"]),
            url: t(&p["url"]),
            status: r["status"].as_u64().unwrap_or(0) as u16,
            ok: r["ok"].as_bool().unwrap_or(false),
            erro: t(&r["error"]),
            ms: r["elapsedMs"].as_f64().unwrap_or(0.) as u64,
            bytes: r["sizeBytes"].as_u64().unwrap_or(0),
            rastro: v["trace"].as_object().map(|m| m.iter().map(|(k, v)| format!("{k}={}", t(v))).collect::<Vec<_>>().join(" ")).unwrap_or_default(),
            id,
        })
    }

    /// Se tem o que se procura no endereço, no nome, no caminho ou nos ids.
    pub fn tem(&self, procura: &str) -> bool {
        use base::texto::sem_acento;
        procura.split_whitespace().all(|p| {
            let p = sem_acento(p);
            [&self.url, &self.nome, &self.caminho, &self.rastro, &self.id, &self.erro, &self.metodo, &self.ambiente].iter().any(|t| sem_acento(t).contains(&p)) || (self.status > 0 && self.status.to_string().starts_with(&p))
        })
    }
}

pub struct Historico {
    pasta: PathBuf,
    /// Do mais novo para o mais velho.
    pub lista: Vec<Resumo>,
}

fn de_um_dia(p: &Path) -> Option<String> {
    let n = p.file_name()?.to_str()?.strip_suffix(".jsonl")?;
    (n.len() == 10 && n.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })).then(|| n.to_owned())
}

impl Historico {
    pub fn vazio(workspace: &Path) -> Self {
        Self { pasta: workspace.join("history"), lista: Vec::new() }
    }

    /// Lê o índice e completa com o que os arquivos dos dias têm a mais.
    pub fn abrir(workspace: &Path) -> Self {
        let mut h = Self::vazio(workspace);
        let indice = h.pasta.join("indice.jsonl");
        let mut por_dia: HashMap<String, Vec<Resumo>> = HashMap::new();
        let mut lidos = 0;
        if let Ok(f) = File::open(&indice) {
            for r in BufReader::new(f).split(b'\n').map_while(Result::ok).filter_map(|l| serde_json::from_slice::<Resumo>(&l).ok()) {
                lidos += 1;
                por_dia.entry(r.dia.clone()).or_default().push(r);
            }
        }
        let mut dias: Vec<(String, PathBuf, u64)> = fs::read_dir(&h.pasta).into_iter().flatten().flatten().filter_map(|e| Some((de_um_dia(&e.path())?, e.path(), e.metadata().ok()?.len()))).collect();
        dias.sort();
        dias.reverse();
        let hoje = chrono::Local::now().date_naive();
        let corte = |d: i64| (hoje - chrono::Duration::days(d)).format("%Y-%m-%d").to_string();
        let mut soma = 0;
        for (dia, p, tamanho) in dias {
            soma += tamanho;
            if (dia < corte(DIAS_CORPO) || soma > TAMANHO_CORPOS) && dia < corte(1) {
                let _ = fs::remove_file(&p);
                continue;
            }
            let v = por_dia.entry(dia.clone()).or_default();
            let certo = completar(&p, &dia, v);
            if certo.is_none() {
                v.clear();
                completar(&p, &dia, v);
            }
        }
        let velho = corte(DIAS_RESUMO);
        h.lista = por_dia.into_values().flatten().filter(|r| r.dia >= velho).collect();
        h.lista.sort_by(|a, b| (b.quando, &b.dia, b.lugar).cmp(&(a.quando, &a.dia, a.lugar)));
        h.lista.dedup_by(|a, b| a.id == b.id);
        if h.lista.len() != lidos {
            h.gravar_indice();
        }
        h
    }

    fn gravar_indice(&self) {
        if !self.pasta.is_dir() {
            return;
        }
        let mut t = Vec::new();
        for r in self.lista.iter().rev() {
            let _ = serde_json::to_writer(&mut t, r);
            t.push(b'\n');
        }
        let _ = base::dados::gravar_ligeiro(&self.pasta.join("indice.jsonl"), &t);
    }

    /// Acrescenta a linha no arquivo do dia.
    pub fn anotar(&mut self, linha: &Value) -> Result<String> {
        super::cofre::criar_so_minha(&self.pasta)?;
        let dia = linha["ts"].as_str().and_then(|t| t.get(..10)).context("envio sem data")?.to_owned();
        let mut f = OpenOptions::new().append(true).create(true).open(self.pasta.join(format!("{dia}.jsonl")))?;
        let lugar = f.seek(SeekFrom::End(0))?;
        let mut t = serde_json::to_vec(linha)?;
        t.push(b'\n');
        f.write_all(&t)?;
        let r = Resumo::da_linha(linha, &dia, lugar).context("envio sem id")?;
        if let Ok(mut f) = OpenOptions::new().append(true).create(true).open(self.pasta.join("indice.jsonl")) {
            let mut t = serde_json::to_vec(&r)?;
            t.push(b'\n');
            let _ = f.write_all(&t);
        }
        let id = r.id.clone();
        self.lista.insert(0, r);
        Ok(id)
    }

    /// O envio inteiro. Nada quando o corpo já saiu do disco.
    pub fn abrir_um(&self, id: &str) -> Option<Value> {
        let r = self.lista.iter().find(|r| r.id == id)?;
        let p = self.pasta.join(format!("{}.jsonl", r.dia));
        let certa = |v: &Value| v["id"] == *id;
        let no_lugar = || {
            let mut f = BufReader::new(File::open(&p).ok()?);
            f.seek(SeekFrom::Start(r.lugar)).ok()?;
            let mut l = Vec::new();
            f.read_until(b'\n', &mut l).ok()?;
            serde_json::from_slice::<Value>(&l).ok().filter(certa)
        };
        // Se o arquivo foi mexido por fora, procura na marra.
        no_lugar().or_else(|| BufReader::new(File::open(&p).ok()?).split(b'\n').map_while(Result::ok).filter_map(|l| serde_json::from_slice::<Value>(&l).ok()).find(certa))
    }

    pub fn tem_corpo(&self, r: &Resumo) -> bool {
        self.pasta.join(format!("{}.jsonl", r.dia)).is_file()
    }

    /// Ids dos envios que têm este texto em qualquer parte, inclusive no corpo.
    pub fn procurar_no_corpo(pasta: &Path, procura: &str, parar: &dyn Fn() -> bool) -> Vec<String> {
        let mut achados = Vec::new();
        let procura = procura.to_lowercase();
        // No arquivo o texto está escapado como JSON.
        let escapada = serde_json::to_string(&procura).unwrap_or_default();
        let escapada = &escapada[1..escapada.len() - 1];
        for p in fs::read_dir(pasta.join("history")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| de_um_dia(p).is_some()) {
            let Ok(f) = File::open(&p) else { continue };
            for l in BufReader::new(f).lines().map_while(Result::ok) {
                if parar() {
                    return achados;
                }
                if l.to_lowercase().contains(escapada)
                    && let Some(id) = serde_json::from_str::<Value>(&l).ok().and_then(|v| v["id"].as_str().map(str::to_owned))
                {
                    achados.push(id);
                }
            }
        }
        achados
    }

    pub fn apagar(&mut self, id: &str) -> Result<()> {
        let Some(i) = self.lista.iter().position(|r| r.id == id) else { return Ok(()) };
        let r = self.lista.remove(i);
        let p = self.pasta.join(format!("{}.jsonl", r.dia));
        if let Ok(b) = fs::read(&p) {
            let mut ficam = Vec::with_capacity(b.len());
            for l in b.split_inclusive(|b| *b == b'\n') {
                if serde_json::from_slice::<Value>(l).is_ok_and(|v| v["id"] == *id) {
                    continue;
                }
                ficam.extend_from_slice(l);
            }
            if ficam.is_empty() { fs::remove_file(&p)? } else { base::dados::gravar_ligeiro(&p, &ficam)? }
            // As linhas andaram de lugar.
            self.lista.retain(|x| x.dia != r.dia);
            let mut v = Vec::new();
            completar(&p, &r.dia, &mut v);
            self.lista.extend(v);
            self.lista.sort_by(|a, b| (b.quando, &b.dia, b.lugar).cmp(&(a.quando, &a.dia, a.lugar)));
        }
        self.gravar_indice();
        Ok(())
    }

    pub fn limpar(&mut self) -> Result<()> {
        for p in fs::read_dir(&self.pasta).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| de_um_dia(p).is_some()) {
            fs::remove_file(p)?;
        }
        self.lista.clear();
        self.gravar_indice();
        Ok(())
    }

    /// Quantas vezes e quando cada request rodou, pelo id e pelo caminho, porque o id muda quando
    /// um request é importado de novo.
    pub fn uso(&self) -> HashMap<String, (usize, i64)> {
        let mut m: HashMap<String, (usize, i64)> = HashMap::new();
        for r in &self.lista {
            for k in [&r.request, &r.caminho] {
                if !k.is_empty() {
                    let e = m.entry(k.clone()).or_default();
                    *e = (e.0 + 1, e.1.max(r.quando));
                }
            }
        }
        m
    }
}

/// Lê do arquivo do dia o que ainda não está em `v`. Nada quando o arquivo não bate com o índice.
fn completar(p: &Path, dia: &str, v: &mut Vec<Resumo>) -> Option<()> {
    let mut f = BufReader::new(File::open(p).ok()?);
    let mut lugar = v.iter().map(|r| r.lugar).max().unwrap_or(0);
    let ultimo = v.iter().max_by_key(|r| r.lugar).map(|r| r.id.clone());
    f.seek(SeekFrom::Start(lugar)).ok()?;
    let mut l = Vec::new();
    let mut primeiro = ultimo.is_some();
    loop {
        l.clear();
        let n = f.by_ref().take(64 << 20).read_until(b'\n', &mut l).ok()?;
        if n == 0 {
            return if primeiro { None } else { Some(()) };
        }
        let r = serde_json::from_slice::<Value>(&l).ok().and_then(|x| Resumo::da_linha(&x, dia, lugar));
        if primeiro {
            if r.is_none_or(|r| Some(r.id) != ultimo) {
                return None;
            }
            primeiro = false;
        } else {
            v.extend(r);
        }
        lugar += n as u64;
    }
}

pub fn novo_id() -> String {
    format!("{:x}{}", modelo::agora_ms(), modelo::sorteio(2))
}

/// Monta a linha de um envio, já sem segredo nenhum.
pub fn linha(id: &str, request: &Request, onde: (&str, &str, &str), ambiente: &str, p: &Preparado, r: &Resultado) -> Value {
    let (request_id, caminho, nome) = onde;
    let s = &r.segredos;
    let limpo = |t: &str| esconder(t, s);
    let headers = |h: &Headers| -> Vec<[String; 2]> {
        h.iter()
            .map(|(k, v)| {
                let t = limpo(v);
                [k.clone(), if MASCARAR.contains(&k.to_lowercase().as_str()) && !t.contains("{{") { mascarar(&t) } else { t }]
            })
            .collect()
    };
    let vazio = Vec::new();
    let (passos, total) = match &r.resposta {
        Ok(x) => (&x.passos, x.total),
        Err(f) => (&f.passos, f.total),
    };
    let recebidos = r.resposta.as_ref().map_or(&vazio, |x| &x.ultimo().headers);
    let mut rastro = serde_json::Map::new();
    for (k, v) in p.pedido.headers.iter().chain(recebidos) {
        let k = k.to_lowercase();
        if RASTRO.contains(&k.as_str()) {
            rastro.insert(k, limpo(v).into());
        }
    }
    let (corpo, cortado) = cortar(limpo(&descrever_corpo(p)), TETO_PEDIDO);
    let resposta = match &r.resposta {
        Ok(x) => {
            let u = x.ultimo();
            let tipo = x.header("content-type").unwrap_or_default();
            let (texto, cortado) = if e_texto(&x.corpo, tipo) { cortar(limpo(&http::texto(&x.corpo, tipo)), TETO_RESPOSTA) } else { (String::new(), !x.corpo.is_empty()) };
            let t = &u.tempos;
            json!({
                "ok": true, "status": u.status, "reason": limpo(&u.motivo), "headers": headers(&u.headers), "body": texto, "bodyTruncated": cortado || x.pela_metade,
                "sizeBytes": x.corpo.len(), "elapsedMs": total.round() as u64, "finalUrl": limpo(&u.url), "error": null,
                "timings": {"dns": t.endereco, "connect": t.conexao, "tls": t.tls, "send": t.envio, "wait": t.espera, "receive": t.resposta},
            })
        }
        Err(f) => json!({
            "ok": false, "status": null, "reason": "", "headers": [], "body": "", "bodyTruncated": false, "sizeBytes": null,
            "elapsedMs": total.round() as u64, "finalUrl": "", "error": limpo(&if f.detalhe.is_empty() || f.detalhe == f.motivo { f.motivo.clone() } else { format!("{} {}", f.motivo, f.detalhe) }),
        }),
    };
    let mut l = json!({
        "id": id,
        "ts": chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "requestId": request_id,
        "requestPath": caminho,
        "name": nome,
        "env": ambiente,
        "request": {
            "method": p.pedido.metodo, "url": limpo(&p.pedido.url), "urlTemplate": limpo(&request.url_inteira()), "headers": headers(&r.headers),
            "body": corpo, "bodyTruncated": cortado, "missingVars": p.faltam,
        },
        "response": resposta,
        "trace": rastro,
    });
    if passos.len() > 1 {
        l["redirects"] = passos[..passos.len() - 1].iter().map(|p| json!({"method": p.metodo, "url": limpo(&p.url), "status": p.status})).collect();
    }
    if !r.conferidas.is_empty() {
        l["checks"] = r.conferidas.iter().map(|c| json!({"from": c.regra.onde, "do": c.regra.conta.chave(), "to": limpo(&c.regra.alvo), "ok": c.certo, "why": limpo(&c.motivo)})).collect();
    }
    l
}

/// Um header que sempre leva credencial.
pub fn sensivel(nome: &str) -> bool {
    MASCARAR.contains(&nome.to_lowercase().as_str())
}

pub fn mascarar(t: &str) -> String {
    let v: Vec<char> = t.chars().collect();
    match v.len() {
        0 => String::new(),
        1..=8 => "***".into(),
        n => format!("{}***{}", v[..4].iter().collect::<String>(), v[n - 2..].iter().collect::<String>()),
    }
}

fn cortar(mut t: String, teto: usize) -> (String, bool) {
    if t.len() <= teto {
        return (t, false);
    }
    let mut n = teto;
    while !t.is_char_boundary(n) {
        n -= 1;
    }
    t.truncate(n);
    (t, true)
}

fn descrever_corpo(p: &Preparado) -> String {
    if let Some(a) = &p.arquivo {
        return format!("arquivo {}", a.display());
    }
    if !p.partes.is_empty() {
        return p.partes.iter().map(|(k, v, a)| if *a { format!("{k}: arquivo {v}") } else { format!("{k}: {v}") }).collect::<Vec<_>>().join("\n");
    }
    p.corpo.clone().unwrap_or_default()
}

/// Se o corpo é texto que dá para mostrar, e não imagem ou arquivo.
pub fn e_texto(b: &[u8], tipo: &str) -> bool {
    let t = tipo.to_lowercase();
    if ["image/", "audio/", "video/", "font/", "octet-stream", "/pdf", "/zip", "gzip"].iter().any(|x| t.contains(x)) && !t.contains("svg") {
        return false;
    }
    let comeco = &b[..b.len().min(4096)];
    let utf16 = comeco.starts_with(&[0xff, 0xfe]) || comeco.starts_with(&[0xfe, 0xff]) || t.contains("utf-16");
    utf16 || !comeco.contains(&0)
}

/// Um request para enviar de novo o que está no histórico. Header mascarado fica de fora.
pub fn para_request(v: &Value) -> Request {
    let p = &v["request"];
    let t = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let mut r = Request::novo(&t(&p["method"]), &t(&p["url"]));
    r.separar_query();
    r.headers = p["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| Some((h.get(0)?.as_str()?, h.get(1)?.as_str()?)))
        .filter(|(k, v)| !(MASCARAR.contains(&k.to_lowercase().as_str()) && v.contains("***")))
        .map(|(k, v)| Linha::nova(k, v))
        .collect();
    let corpo = t(&p["body"]);
    if !corpo.is_empty() {
        let tipo = r.headers.iter().find(|h| h.chave.eq_ignore_ascii_case("content-type")).map(|h| h.valor.to_lowercase()).unwrap_or_default();
        r.corpo = Corpo::novo(if tipo.contains("json") { Modo::Json } else if tipo.contains("urlencoded") { Modo::Formulario } else { Modo::Texto }, corpo);
    }
    r
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::nucleo::http::{Passo, Resposta};

    fn pasta(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("conduit-hist-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    fn envio(url: &str, corpo: &str) -> Value {
        let mut p = Preparado::default();
        p.pedido.metodo = "POST".into();
        p.pedido.url = url.into();
        p.corpo = Some("senha=abc123".into());
        let passo = Passo { status: 200, motivo: "OK".into(), headers: vec![("X-Request-Id".into(), "rastro-9".into()), ("Set-Cookie".into(), "s=0123456789".into())], url: url.into(), ..Default::default() };
        let r = Resultado {
            resposta: Ok(Box::new(Resposta { passos: vec![passo], corpo: corpo.into(), total: 12.6, ..Default::default() })),
            conferidas: vec![],
            auth: String::new(),
            segredos: vec![("senha".into(), "abc123".into())],
            headers: vec![("Authorization".into(), "Bearer abc123".into()), ("Cookie".into(), "curto".into())],
        };
        linha(&novo_id(), &Request::novo("POST", url), ("req-1", "A / B", "B"), "local", &p, &r)
    }

    #[test]
    fn anota_acha_apaga_e_se_refaz() {
        let ws = pasta("volta");
        let mut h = Historico::abrir(&ws);
        let ids: Vec<String> = (0..5)
            .map(|i| {
                std::thread::sleep(std::time::Duration::from_millis(2));
                h.anotar(&envio(&format!("http://a/{i}?k=abc123"), &format!("Olá \"{i}\" abc123"))).unwrap()
            })
            .collect();
        let v = h.abrir_um(&ids[2]).unwrap();
        assert_eq!(v["request"]["url"], "http://a/2?k={{senha}}");
        assert_eq!(v["response"]["body"], "Olá \"2\" {{senha}}");
        assert_eq!(v["request"]["headers"][0][1], "Bearer {{senha}}");
        assert_eq!((v["request"]["headers"][1][1].as_str(), v["response"]["headers"][1][1].as_str()), (Some("***"), Some("s=01***89")));
        assert_eq!(v["response"]["elapsedMs"], 13);
        assert!(h.lista[0].tem("rastro-9 a/4") && !h.lista[0].tem("a/3") && h.lista[0].tem("200"));
        assert_eq!(h.uso()["A / B"].0, 5);
        assert_eq!(Historico::procurar_no_corpo(&ws, "OLÁ \"3\"", &|| false), [ids[3].clone()]);
        // Reabrir dá na mesma, com ou sem índice.
        assert_eq!(Historico::abrir(&ws).lista, h.lista);
        fs::remove_file(ws.join("history/indice.jsonl")).unwrap();
        assert_eq!(Historico::abrir(&ws).lista, h.lista);
        // Uma linha escrita pelo Conduit 1 enquanto o índice dormia aparece.
        let dia = ws.join(format!("history/{}.jsonl", h.lista[0].dia));
        let mut f = OpenOptions::new().append(true).open(&dia).unwrap();
        writeln!(f, "lixo\n{}", envio("http://velho/", "x")).unwrap();
        let mut h = Historico::abrir(&ws);
        assert_eq!((h.lista.len(), h.lista[0].url.as_str()), (6, "http://velho/"));
        h.apagar(&ids[0]).unwrap();
        assert_eq!(h.abrir_um(&ids[4]).unwrap()["id"], ids[4]);
        assert!(h.abrir_um(&ids[0]).is_none());
        assert_eq!(Historico::abrir(&ws).lista, h.lista);
        h.limpar().unwrap();
        assert!(Historico::abrir(&ws).lista.is_empty());
        fs::remove_dir_all(ws).unwrap();
    }

    #[test]
    fn volta_a_ser_request() {
        let r = para_request(&envio("http://a/x?b=1", ""));
        assert_eq!((r.url.as_str(), r.params[0].chave.as_str(), r.headers.len()), ("http://a/x", "b", 1));
        assert_eq!(r.corpo.texto, "senha={{senha}}");
    }

    #[test]
    fn o_que_e_texto() {
        assert!(e_texto(b"{}", "application/json") && e_texto(b"<svg/>", "image/svg+xml"));
        assert!(!e_texto(b"\x89PNG", "image/png") && !e_texto(b"a\0b", ""));
    }
}
