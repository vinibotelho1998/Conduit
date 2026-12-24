//! A resposta preparada fora da tela: texto, JSON lido, imagem e o que mais for caro de montar.
//! Serve igual para um envio agora, um do histórico e um exemplo guardado.
use crate::nucleo::{
    envio::{Conferida, Preparado, Resultado},
    historico,
    http::{Headers, Passo, Tempos},
    json::Json,
    modelo::{Conta, Regra},
    x509,
};
use base::texto::tamanho;
use egui::ColorImage;
use serde_json::{Value, json};
use std::sync::Arc;

/// Até aqui o corpo aparece inteiro num editor que dá para escolher e copiar. Depois disso, por linhas.
pub const TETO_DO_TEXTO: usize = 512 * 1024;

#[derive(Default)]
pub struct Chegou {
    /// O id no histórico. Vazio quando não está nele.
    pub id: String,
    pub nome: String,
    pub quando: i64,
    pub status: u16,
    pub motivo: String,
    pub falha: Option<Falhou>,
    pub pela_metade: bool,
    pub ms: f64,
    pub bytes: u64,
    pub trafegado: u64,
    pub tipo: String,
    pub corpo: Vec<u8>,
    /// Falso quando o corpo não é texto.
    pub e_texto: bool,
    /// Como veio.
    pub texto: String,
    pub json: Option<Json>,
    /// O JSON com recuo. Vazio quando não é JSON.
    pub arrumado: String,
    pub imagem: Option<ColorImage>,
    pub cortado: bool,
    pub aviso: Option<String>,
    pub headers: Headers,
    pub cookies: Vec<(String, String)>,
    pub conferidas: Vec<Conferida>,
    pub passos: Vec<Passo>,
    /// Dados do certificado do servidor, uma lista por passo.
    pub certificados: Vec<Vec<(String, String)>>,
    pub metodo: String,
    pub url: String,
    pub enviados: Headers,
    pub pedido: String,
    pub auth: String,
    pub segredos: Vec<(String, String)>,
}

#[derive(Clone, Default, Debug)]
pub struct Falhou {
    pub motivo: String,
    pub detalhe: String,
    pub parado: bool,
}

/// O nome de cada status, para quando o servidor não manda.
pub fn nome_do_status(s: u16) -> &'static str {
    match s {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        418 => "I'm a teapot",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

/// O que cada status quer dizer, em português.
pub fn explicar_status(s: u16) -> &'static str {
    match s {
        200 => "Deu certo.",
        201 => "Criado.",
        202 => "Aceito, ainda em processamento.",
        204 => "Deu certo, sem nada para devolver.",
        301 | 308 => "Mudou de endereço de vez.",
        302 | 303 | 307 => "Está em outro endereço por enquanto.",
        304 => "Não mudou desde a última vez.",
        400 => "O servidor não entendeu o pedido.",
        401 => "Falta autenticação, ou ela não vale mais.",
        403 => "A autenticação vale, mas não dá acesso a isto.",
        404 => "Não existe nada neste endereço.",
        405 => "O endereço existe, mas não aceita este método.",
        408 | 504 => "Demorou demais.",
        409 => "Conflita com o estado atual.",
        413 => "O corpo é grande demais para o servidor.",
        415 => "O servidor não aceita este tipo de conteúdo.",
        422 => "O formato está certo, mas algum valor não vale.",
        429 => "Pedidos demais em pouco tempo.",
        500 => "O servidor falhou por dentro.",
        502 => "Quem está atrás do servidor respondeu errado.",
        503 => "Fora do ar ou sobrecarregado.",
        100..=199 => "Informação.",
        200..=299 => "Deu certo.",
        300..=399 => "Está em outro endereço.",
        400..=499 => "Problema no pedido.",
        500..=599 => "Problema no servidor.",
        _ => "",
    }
}

pub fn tempo(ms: f64) -> String {
    let n = |v: f64, casas: usize| format!("{v:.casas$}").replace('.', ",");
    if ms < 1. {
        "menos de 1 ms".into()
    } else if ms < 1000. {
        format!("{ms:.0} ms")
    } else if ms < 60_000. {
        format!("{} s", n(ms / 1000., if ms < 10_000. { 2 } else { 1 }))
    } else {
        format!("{} min {} s", (ms / 60_000.) as u64, ((ms % 60_000.) / 1000.) as u64)
    }
}

fn fichas(passos: &[Passo]) -> Vec<Vec<(String, String)>> {
    passos
        .iter()
        .map(|p| {
            let Some(t) = &p.tls else { return vec![] };
            let mut v = vec![("Segurança".to_owned(), format!("{}, {}", t.versao, t.cifra)), ("Identidade".into(), if t.conferido { "conferida".into() } else { "não conferida, como pedido nos ajustes".into() })];
            if let Some(f) = t.cadeia.first().and_then(|c| x509::ficha(c).ok()) {
                v.push(("Certificado de".into(), f.nome().to_owned()));
                v.push(("Emitido por".into(), f.quem_assinou().to_owned()));
                v.push(("Vale até".into(), base::texto::data_e_hora(f.ate)));
                if !f.nomes.is_empty() {
                    v.push(("Vale para".into(), f.nomes.join(", ")));
                }
            }
            if let Some(c) = &t.cliente {
                v.push(("Certificado meu".into(), c.clone()));
            } else if t.pede_cliente {
                v.push(("Certificado meu".into(), "o servidor pediu um, e nenhum foi".into()));
            }
            v
        })
        .collect()
}

impl Chegou {
    /// Lê o corpo. É a parte demorada, e roda fora da janela.
    fn ler_corpo(&mut self) {
        if self.e_texto {
            let t = self.texto.trim_start();
            if self.tipo.contains("json") || t.starts_with(['{', '[']) {
                self.json = Json::ler(self.texto.clone()).ok();
                self.arrumado = self.json.as_ref().map(Json::arrumado).unwrap_or_default();
            }
        } else if let Ok(i) = image::load_from_memory(&self.corpo) {
            let i = if i.width().max(i.height()) > 4096 { i.thumbnail(4096, 4096) } else { i }.to_rgba8();
            self.imagem = Some(ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()));
        }
    }

    pub fn de_resultado(id: &str, nome: &str, p: &Preparado, r: Resultado) -> Self {
        let mut c = Self { id: id.into(), nome: nome.into(), quando: base::texto::agora(), metodo: p.pedido.metodo.clone(), url: p.pedido.url.clone(), enviados: r.headers, auth: r.auth, conferidas: r.conferidas, segredos: r.segredos, ..Default::default() };
        c.pedido = if let Some(a) = &p.arquivo {
            format!("Conteúdo de {}", a.display())
        } else if !p.partes.is_empty() {
            p.partes.iter().map(|(k, v, a)| if *a { format!("{k}: arquivo {v}\n") } else { format!("{k}: {v}\n") }).collect()
        } else {
            p.corpo.clone().unwrap_or_default()
        };
        match r.resposta {
            Ok(x) => {
                let x = *x;
                let u = x.ultimo();
                c.status = u.status;
                c.motivo = u.motivo.clone();
                c.headers = u.headers.clone();
                // O que foi de verdade está no último passo, depois dos redirecionamentos.
                (c.metodo, c.url, c.enviados) = (u.metodo.clone(), u.url.clone(), if u.enviados.is_empty() { c.enviados } else { u.enviados.clone() });
                c.tipo = x.header("content-type").unwrap_or_default().to_lowercase();
                c.ms = x.total;
                c.trafegado = x.trafegado;
                c.bytes = x.corpo.len() as u64;
                c.aviso = x.aviso.clone();
                c.pela_metade = x.pela_metade;
                c.e_texto = historico::e_texto(&x.corpo, &c.tipo);
                c.texto = if c.e_texto { crate::nucleo::http::texto(&x.corpo, x.header("content-type").unwrap_or_default()) } else { String::new() };
                c.cookies = c.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).map(|(_, v)| v.split_once('=').map_or((v.clone(), String::new()), |(a, b)| (a.to_owned(), b.to_owned()))).collect();
                c.passos = x.passos;
                c.corpo = x.corpo;
            }
            Err(f) => {
                c.ms = f.total;
                c.passos = f.passos;
                c.falha = Some(Falhou { motivo: f.motivo, detalhe: f.detalhe, parado: f.parado });
            }
        }
        c.certificados = fichas(&c.passos);
        c.ler_corpo();
        c
    }

    fn pares(v: &Value) -> Headers {
        v.as_array().into_iter().flatten().filter_map(|h| Some((h.get(0)?.as_str()?.to_owned(), h.get(1)?.as_str()?.to_owned()))).collect()
    }

    /// Um envio que está no histórico.
    pub fn do_historico(v: &Value) -> Self {
        let (p, r) = (&v["request"], &v["response"]);
        let t = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let erro = t(&r["error"]);
        let mut c = Self {
            id: t(&v["id"]),
            nome: t(&v["name"]),
            quando: chrono::NaiveDateTime::parse_from_str(&t(&v["ts"]), "%Y-%m-%dT%H:%M:%S").ok().and_then(|d| d.and_local_timezone(chrono::Local).earliest()).map_or(0, |d| d.timestamp()),
            status: r["status"].as_u64().unwrap_or(0) as u16,
            motivo: t(&r["reason"]),
            ms: r["elapsedMs"].as_f64().unwrap_or(0.),
            bytes: r["sizeBytes"].as_u64().or(r["size"].as_u64()).unwrap_or(0),
            headers: Self::pares(&r["headers"]),
            texto: t(&r["body"]),
            cortado: r["bodyTruncated"] == true,
            metodo: t(&p["method"]),
            url: t(&p["url"]),
            enviados: Self::pares(&p["headers"]),
            pedido: t(&p["body"]),
            ..Default::default()
        };
        if !erro.is_empty() {
            c.falha = Some(Falhou { motivo: erro, ..Default::default() });
        }
        c.conferidas = v["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| Conferida { regra: Regra { onde: t(&x["from"]), conta: Conta::TODAS.into_iter().find(|c| c.chave() == x["do"]).unwrap_or_default(), alvo: t(&x["to"]) }, achado: None, certo: x["ok"] == true, motivo: t(&x["why"]) })
            .collect();
        let n = |k: &str| r["timings"][k].as_f64().unwrap_or(0.);
        if r["timings"].is_object() {
            for x in v["redirects"].as_array().into_iter().flatten() {
                c.passos.push(Passo { metodo: t(&x["method"]), url: t(&x["url"]), status: x["status"].as_u64().unwrap_or(0) as u16, ..Default::default() });
            }
            c.passos.push(Passo { metodo: c.metodo.clone(), url: c.url.clone(), status: c.status, tempos: Tempos { endereco: n("dns"), conexao: n("connect"), tls: n("tls"), envio: n("send"), espera: n("wait"), resposta: n("receive"), total: c.ms }, ..Default::default() });
        }
        c.fechar_do_arquivo();
        c
    }

    /// Uma resposta guardada dentro do request.
    pub fn do_exemplo(v: &Value) -> Self {
        let mut junto = v.clone();
        junto["ts"] = v["savedAt"].clone();
        for k in ["status", "reason", "ok", "error", "elapsedMs", "sizeBytes", "size"] {
            junto["response"][k] = v[k].clone();
        }
        Self::do_historico(&junto)
    }

    fn fechar_do_arquivo(&mut self) {
        self.tipo = crate::nucleo::http::header(&self.headers, "content-type").unwrap_or_default().to_lowercase();
        self.cookies = self.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).map(|(_, v)| v.split_once('=').map_or((v.clone(), String::new()), |(a, b)| (a.to_owned(), b.to_owned()))).collect();
        self.e_texto = !self.texto.is_empty() || self.bytes == 0;
        self.corpo = self.texto.clone().into_bytes();
        self.certificados = fichas(&self.passos);
        self.ler_corpo();
    }

    /// Para guardar dentro do request, já sem segredo.
    pub fn para_exemplo(&self, nome: &str) -> Value {
        const TETO: usize = 200_000;
        let limpo = |t: &str| crate::nucleo::variaveis::esconder(t, &self.segredos);
        let pares = |h: &Headers| -> Value { h.iter().map(|(k, v)| { let v = limpo(v); json!([k, if historico::sensivel(k) && !v.contains("{{") { historico::mascarar(&v) } else { v }]) }).collect() };
        let corte = |t: &str| limpo(t).chars().take(TETO).collect::<String>();
        json!({
            "id": format!("ex-{}", crate::nucleo::modelo::sorteio(3)), "name": nome, "savedAt": chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
            "status": self.status, "reason": self.motivo, "ok": self.falha.is_none(), "error": null, "elapsedMs": self.ms.round() as u64, "sizeBytes": self.bytes,
            "request": {"method": self.metodo, "url": limpo(&self.url), "headers": pares(&self.enviados), "body": corte(&self.pedido)},
            "response": {"headers": pares(&self.headers), "body": corte(&self.texto)},
        })
    }

    pub fn certo(&self) -> bool {
        self.falha.is_none() && !self.pela_metade && (200..400).contains(&self.status)
    }

    pub fn resumo(&self) -> String {
        match &self.falha {
            Some(f) => f.motivo.clone(),
            None => format!("{} {} em {}, {}", self.status, self.motivo_ou_nome(), tempo(self.ms), tamanho(self.bytes)),
        }
    }

    pub fn motivo_ou_nome(&self) -> &str {
        if self.motivo.trim().is_empty() { nome_do_status(self.status) } else { &self.motivo }
    }

    /// Um nome de arquivo para salvar o corpo.
    pub fn arquivo(&self) -> String {
        let fim = self.url.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        let dito = crate::nucleo::http::header(&self.headers, "content-disposition").and_then(|v| v.split(';').find_map(|p| p.trim().strip_prefix("filename=").map(|n| n.trim_matches('"').to_owned())));
        let nome = crate::nucleo::sftp::nome_local(dito.as_deref().unwrap_or(fim));
        if nome.contains('.') && dito.is_some() {
            return nome;
        }
        let ext = match self.tipo.split(';').next().unwrap_or_default().trim() {
            t if t.contains("json") => "json",
            t if t.contains("html") => "html",
            t if t.contains("svg") => "svg",
            t if t.contains("xml") => "xml",
            "text/csv" => "csv",
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            "application/pdf" => "pdf",
            "application/zip" => "zip",
            t if t.starts_with("text/") => "txt",
            _ => "bin",
        };
        let base = if nome.is_empty() || nome.contains(':') { "resposta".to_owned() } else { nome };
        if base.to_lowercase().ends_with(&format!(".{ext}")) || (ext == "bin" && base.contains('.')) { base } else { format!("{base}.{ext}") }
    }

    /// As linhas do Folha: o arrumado quando é JSON.
    pub fn para_ler(&self) -> &str {
        if self.arrumado.is_empty() { &self.texto } else { &self.arrumado }
    }

    pub fn pronto(self) -> Arc<Self> {
        Arc::new(self)
    }
}
