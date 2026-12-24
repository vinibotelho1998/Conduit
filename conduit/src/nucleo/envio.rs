//! De um request com variáveis ao pedido pronto para a rede, e do pedido à resposta conferida.
use super::{
    auth::{self, Aplicada, MARCA_DO_TOKEN},
    cofre::{Cofre, Segredos},
    cookies::Cookies,
    http::{self, Evento, Falha, Headers, Parte, Pedido, Resposta},
    json::Json,
    modelo::{Arvore, Conta, Linha, Modo, No, Regra, Request, ativas, codificar_pares, decodificar, formulario_de, ler_query, partir_url, sorteio},
    rede::{self, Proxy},
    variaveis::{MARCA, Troca, Variaveis},
};
use base::processo::Parar;
use regex::Regex;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CertDoHost {
    /// Um nome, ou `*.dominio`.
    pub host: String,
    pub arquivo: PathBuf,
    pub senha: String,
}

/// Os certificados que valem para um envio. Cada salto escolhe o do host dele.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Certificados {
    pub ca: Option<PathBuf>,
    pub lista: Vec<CertDoHost>,
}

impl Certificados {
    pub fn do_host(&self, host: &str) -> Option<&CertDoHost> {
        self.lista.iter().find(|c| combina(&c.host, host))
    }

    pub fn do_workspace(a: &Arvore, raiz: &Path, segredos: &Segredos) -> Self {
        Self {
            ca: Some(a.ca.trim()).filter(|c| !c.is_empty()).map(|c| caminho(raiz, c)),
            lista: a
                .certificados
                .iter()
                .filter(|c| c.ligado && !c.arquivo.trim().is_empty())
                .map(|c| CertDoHost { host: c.host.clone(), arquivo: caminho(raiz, &c.arquivo), senha: segredos.get(&senha_do_certificado(&c.host)).cloned().unwrap_or_default() })
                .collect(),
        }
    }
}

/// O nome da senha de um certificado no cofre.
pub fn senha_do_certificado(host: &str) -> String {
    format!("cert:{host}:senha")
}

pub fn combina(padrao: &str, host: &str) -> bool {
    let (p, h) = (padrao.trim().to_lowercase(), host.to_lowercase());
    match p.strip_prefix("*.") {
        Some(d) => !d.is_empty() && (h == d || h.ends_with(&p[1..])),
        None => !p.is_empty() && h == p,
    }
}

/// Um caminho escrito pela pessoa: aceita `~`, e o relativo parte da pasta do workspace.
pub fn caminho(raiz: &Path, t: &str) -> PathBuf {
    let t = t.trim();
    match t.strip_prefix("~/").or(t.strip_prefix("~\\")) {
        Some(r) => base::sistema::casa().join(r),
        None => raiz.join(t),
    }
}

/// O que um envio precisa saber além do request.
pub struct Contexto<'a> {
    pub raiz: &'a Path,
    pub linhagem: &'a [&'a No],
    pub variaveis: &'a Variaveis,
    pub segredos: &'a Segredos,
    pub certificados: Certificados,
    pub cookies: Cookies,
    pub proxy: Proxy,
    /// Deixa os segredos como `{{nome}}`, para código que vai ser colado em outro lugar.
    pub esconder: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Preparado {
    pub pedido: Pedido,
    /// O corpo como texto, quando ele é texto.
    pub corpo: Option<String>,
    pub auth: Aplicada,
    pub faltam: Vec<String>,
    pub segredos: Vec<(String, String)>,
    /// A url veio sem esquema e supus http.
    pub supus_http: bool,
    pub regras: Vec<Regra>,
    /// Os campos do multipart: nome, valor ou caminho, e se é arquivo.
    pub partes: Vec<(String, String, bool)>,
    /// O corpo que é um arquivo inteiro.
    pub arquivo: Option<PathBuf>,
}

static ESQUEMA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*://").unwrap());

pub fn preparar(r: &Request, c: &Contexto) -> Preparado {
    let mut t = Troca::nova(c.variaveis);
    t.esconder = c.esconder;
    let mut p = Pedido {
        metodo: if r.metodo.trim().is_empty() { "GET".into() } else { t.em(r.metodo.trim()).to_uppercase() },
        limite: (r.ajustes.limite > 0.).then(|| Duration::from_secs_f64(r.ajustes.limite.min(86400.))),
        conferir: r.ajustes.conferir,
        seguir: r.ajustes.seguir,
        certificados: c.certificados.clone(),
        cookies: c.cookies.clone(),
        proxy: c.proxy.clone(),
        ..Default::default()
    };

    // Endereço copiado de documento chega com quebra de linha e espaço nas pontas.
    let mut url = t.em(&r.url).replace(['\r', '\n', '\t'], "").trim().to_owned();
    let supus_http = !url.is_empty() && !url.starts_with("{{") && !ESQUEMA.is_match(&url);
    if supus_http {
        url = format!("http://{url}");
    }
    // A lista de params manda na query. O que estiver na url só vale quando a lista está vazia.
    let mut params: Vec<(String, String)> = ativas(&r.params).map(|l| (t.em(l.chave.trim()), t.em(&l.valor))).collect();
    let so_da_url = r.params.iter().all(Linha::vazia);

    p.headers = ativas(&r.headers).map(|l| (t.em(l.chave.trim()), t.em(&l.valor))).collect();
    let mut partes = Vec::new();
    let corpo = montar_corpo(r, c.raiz, &mut t, &mut p, &mut partes);
    let arquivo = if let (Modo::Arquivo, Some(Parte::Arquivo(a))) = (r.corpo.modo, p.corpo.first()) { Some(a.clone()) } else { None };

    let (qual, origem) = auth::efetiva(r, c.linhagem);
    let mut aplicada = qual.map(|a| auth::aplicar(a, &mut t, c.segredos)).unwrap_or_default();
    aplicada.origem = origem;
    // O header escrito no request ganha do da auth, para dar para trocar num caso só.
    for (k, v) in &aplicada.headers {
        if http::header(&p.headers, k).is_none() {
            p.headers.push((k.clone(), v.clone()));
        }
        p.credenciais.push(k.clone());
    }
    if !aplicada.cookies.is_empty() {
        let novos = aplicada.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
        let i = p.headers.iter().position(|(k, _)| k.eq_ignore_ascii_case("cookie"));
        match i {
            Some(i) => p.headers[i].1 += &format!("; {novos}"),
            None => p.headers.push(("Cookie".into(), novos)),
        }
    }
    params.extend(aplicada.params.clone());
    p.url = com_query(&url, &params, so_da_url);

    let mut segredos = t.segredos;
    segredos.sort();
    segredos.dedup();
    Preparado { pedido: p, corpo, auth: aplicada, faltam: t.faltam, segredos, supus_http, regras: r.regras.clone(), partes, arquivo }
}

/// Codifica os params, deixando legível a variável que ficou sem trocar.
fn com_query(url: &str, params: &[(String, String)], junta: bool) -> String {
    if params.is_empty() && junta {
        return url.to_owned();
    }
    let (base, da_url) = partir_url(url);
    let linhas: Vec<Linha> = params.iter().map(|(k, v)| Linha::nova(k, v)).collect();
    let nova: Vec<String> = da_url.filter(|_| junta).into_iter().chain(Some(formulario_de(&linhas))).filter(|q| !q.is_empty()).collect();
    let (antes, ancora) = base.split_once('#').map_or((base.as_str(), None), |(a, b)| (a, Some(b)));
    format!("{antes}{}{}{}", if nova.is_empty() { "" } else { "?" }, nova.join("&"), ancora.map(|a| format!("#{a}")).unwrap_or_default())
}

fn montar_corpo(r: &Request, raiz: &Path, t: &mut Troca, p: &mut Pedido, partes: &mut Vec<(String, String, bool)>) -> Option<String> {
    let tipo = |p: &mut Pedido, valor: String| {
        if http::header(&p.headers, "content-type").is_none() {
            p.headers.push(("Content-Type".into(), valor));
        }
    };
    let texto = match r.corpo.modo {
        Modo::Nenhum => return None,
        Modo::Json | Modo::Texto => {
            if r.corpo.texto.is_empty() {
                return None;
            }
            if r.corpo.modo == Modo::Json {
                tipo(p, "application/json".into());
            }
            t.em(&r.corpo.texto)
        }
        Modo::Formulario => {
            if r.corpo.texto.trim().is_empty() {
                return None;
            }
            tipo(p, "application/x-www-form-urlencoded".into());
            formulario(&r.corpo.texto, t)
        }
        Modo::GraphQl => {
            tipo(p, "application/json".into());
            let variaveis = t.em(&r.corpo.variaveis);
            let consulta = serde_json::to_string(&t.em(&r.corpo.texto)).unwrap_or_default();
            // As variáveis vão como foram escritas, para nenhum número mudar.
            match Json::ler_com_variaveis(&*variaveis) {
                Ok(j) => format!("{{\"query\":{consulta},\"variables\":{}}}", j.apertado()),
                Err(_) => format!("{{\"query\":{consulta}}}"),
            }
        }
        Modo::Arquivo => {
            let a = t.em(&r.corpo.arquivo);
            if a.trim().is_empty() {
                return None;
            }
            tipo(p, tipo_do_arquivo(&a).into());
            p.corpo = vec![Parte::Arquivo(caminho(raiz, &a))];
            return None;
        }
        Modo::Partes => {
            let limite = format!("----conduit{}", sorteio(12));
            tipo(p, format!("multipart/form-data; boundary={limite}"));
            let nome = |n: &str| n.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
            for l in ativas(&r.corpo.partes) {
                let (k, v) = (t.em(l.chave.trim()), t.em(&l.valor));
                let mut cabeca = format!("--{limite}\r\nContent-Disposition: form-data; name=\"{}\"", nome(&k));
                partes.push((k.clone(), if l.e_arquivo() { caminho(raiz, &v).to_string_lossy().into_owned() } else { v.clone() }, l.e_arquivo()));
                if l.e_arquivo() {
                    let a = caminho(raiz, &v);
                    let n = a.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    cabeca += &format!("; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", nome(&n), tipo_do_arquivo(&v));
                    p.corpo.extend([Parte::Bytes(cabeca.into_bytes()), Parte::Arquivo(a), Parte::Bytes(b"\r\n".to_vec())]);
                } else {
                    p.corpo.push(Parte::Bytes(format!("{cabeca}\r\n\r\n{v}\r\n").into_bytes()));
                }
            }
            p.corpo.push(Parte::Bytes(format!("--{limite}--\r\n").into_bytes()));
            return None;
        }
    };
    p.corpo = vec![Parte::Bytes(texto.clone().into_bytes())];
    Some(texto)
}

/// Troca as variáveis dentro de cada campo e codifica o resultado, para um valor com `&` não virar
/// dois campos. Um pedaço que é só `{{variável}}` entra como está: ele traz os campos prontos.
fn formulario(texto: &str, t: &mut Troca) -> String {
    let limpo = texto.replace(['\r', '\n'], "");
    limpo
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            if !p.contains('=') && MARCA.find(p.trim()).is_some_and(|m| m.as_str() == p.trim()) {
                return t.em(p.trim());
            }
            let l = ler_query(p).pop().unwrap_or_default();
            let (k, v) = (t.em(&l.chave), t.em(&l.valor));
            if t.esconder || !p.contains('=') { formulario_de(&[Linha::nova(k, v)]) } else { codificar_pares([(k.as_str(), v.as_str())]) }
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// Os campos de um formulário que mora no texto do corpo, para mostrar em tabela.
pub fn campos_do_formulario(texto: &str) -> Vec<Linha> {
    texto.replace(['\r', '\n'], "").split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').map_or_else(|| Linha::nova(decodificar(p), ""), |(k, v)| Linha::nova(decodificar(k), decodificar(v)))).collect()
}

pub fn tipo_do_arquivo(nome: &str) -> &'static str {
    let x = nome.rsplit(['.', '/', '\\']).next().unwrap_or_default().to_lowercase();
    match x.as_str() {
        "json" => "application/json",
        "xml" => "application/xml",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "yaml" | "yml" => "application/yaml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "p7s" | "p7m" => "application/pkcs7-mime",
        _ => "application/octet-stream",
    }
}

/// Uma regra conferida contra a resposta.
#[derive(Clone, Debug, PartialEq)]
pub struct Conferida {
    pub regra: Regra,
    /// O valor achado, se achou.
    pub achado: Option<String>,
    pub certo: bool,
    pub motivo: String,
}

/// O que aconteceu com um envio, tendo dado certo ou não.
pub struct Resultado {
    pub resposta: Result<Box<Resposta>, Box<Falha>>,
    pub conferidas: Vec<Conferida>,
    /// A auth como ficou, já com o token.
    pub auth: String,
    pub segredos: Vec<(String, String)>,
    /// O pedido como foi, com o token no lugar.
    pub headers: Headers,
}

/// Envia de verdade. Pede o token se faltar, e roda fora da thread da janela.
pub fn enviar(mut p: Preparado, cofre: &Cofre, parar: &Parar, ver: &mut dyn FnMut(Evento)) -> Resultado {
    let mut falhou = p.auth.erro.clone();
    let marca = |v: &str| v.ends_with(MARCA_DO_TOKEN);
    let mut parado = false;
    // Um Authorization escrito no request ganha da auth, e aí o token não vai a lugar nenhum.
    if falhou.is_none()
        && let Some(t) = p.auth.token.clone().filter(|_| p.pedido.headers.iter().any(|(_, v)| marca(v)))
    {
        match t.pedir(&p.pedido.proxy, &p.pedido.certificados, parar) {
            Ok((token, guardar, detalhe)) => {
                for (_, v) in p.pedido.headers.iter_mut().filter(|(_, v)| marca(v)) {
                    *v = format!("{} {token}", t.prefixo);
                }
                p.segredos.push(("auth.oauth2".into(), token));
                p.auth.detalhe = detalhe;
                if let Some(g) = guardar {
                    // Sem o cofre, o próximo envio pede outro token. Não é motivo para parar.
                    let _ = cofre.mudar(|c| drop(c.insert(t.chave(), g)));
                }
            }
            Err(e) => {
                parado = e.is::<rede::Parado>();
                falhou = Some(format!("{e:#}"));
            }
        }
    }
    let resposta = match falhou {
        Some(motivo) => Err(Box::new(Falha { motivo: if parado { "Envio cancelado".into() } else { motivo }, parado, cookies: p.pedido.cookies.clone(), ..Default::default() })),
        None => http::enviar(&p.pedido, parar, ver),
    };
    let conferidas = resposta.as_ref().ok().filter(|r| !(r.pela_metade && parar.pedido())).map(|r| conferir(&p.regras, r)).unwrap_or_default();
    Resultado { resposta, conferidas, auth: p.auth.detalhe, segredos: p.segredos, headers: p.pedido.headers }
}

/// Confere cada regra. A leitura do JSON é feita uma vez só.
pub fn conferir(regras: &[Regra], r: &Resposta) -> Vec<Conferida> {
    let mut json = None;
    regras
        .iter()
        .filter(|x| !x.onde.trim().is_empty())
        .map(|regra| {
            let onde = regra.onde.trim();
            let achado: Result<Option<String>, String> = match onde.to_lowercase().as_str() {
                "status" => Ok(Some(r.ultimo().status.to_string())),
                "tempo" => Ok(Some(format!("{:.0}", r.total))),
                "tamanho" => Ok(Some(r.corpo.len().to_string())),
                "corpo" => Ok(Some(http::texto(&r.corpo, r.header("content-type").unwrap_or_default()))),
                l if l.starts_with("header.") => Ok(r.header(onde[7..].trim()).map(str::to_owned)),
                l if l.starts_with("cookie.") => Ok(r.cookies.0.values().find_map(|c| c.get(onde[7..].trim()).cloned())),
                _ => {
                    let j = json.get_or_insert_with(|| Json::ler(http::texto(&r.corpo, r.header("content-type").unwrap_or_default())));
                    match j {
                        Ok(j) => j.buscar(onde).map(|v| v.first().map(|n| j.valor(*n))),
                        Err(_) => Err("a resposta não é JSON".into()),
                    }
                }
            };
            let (achado, problema) = match achado {
                Ok(a) => (a, None),
                Err(e) => (None, Some(e)),
            };
            let numero = |t: &str| t.trim().parse::<f64>().ok();
            let com = |f: &dyn Fn(&str) -> bool| achado.as_deref().is_some_and(f);
            let igual = |v: &str| v == regra.alvo || matches!((numero(v), numero(&regra.alvo)), (Some(a), Some(b)) if a == b);
            let certo = match regra.conta {
                Conta::Guardar => achado.is_some() && !regra.alvo.trim().is_empty(),
                Conta::Existe => achado.is_some(),
                Conta::Igual => com(&igual),
                Conta::Diferente => problema.is_none() && !com(&igual),
                Conta::Contem => com(&|v| v.contains(&regra.alvo)),
                Conta::Maior => com(&|v| numero(v).zip(numero(&regra.alvo)).is_some_and(|(a, b)| a > b)),
                Conta::Menor => com(&|v| numero(v).zip(numero(&regra.alvo)).is_some_and(|(a, b)| a < b)),
            };
            let motivo = match (&problema, &achado) {
                (Some(p), _) => p.clone(),
                _ if regra.conta == Conta::Guardar && regra.alvo.trim().is_empty() => "falta o nome da variável".into(),
                (_, None) => format!("{onde} não veio na resposta"),
                (_, Some(a)) => {
                    let curto: String = a.chars().take(80).collect();
                    if a.chars().count() > 80 { format!("veio {curto}…") } else if a.is_empty() { "veio vazio".into() } else { format!("veio {curto}") }
                }
            };
            Conferida { regra: regra.clone(), achado, certo, motivo }
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::nucleo::{
        http::Passo,
        modelo::{Auth, Corpo, TipoDeAuth},
        variaveis::{Escopo, Variavel},
    };

    fn variaveis() -> Variaveis {
        [("base", "http://a.b/v1", false), ("nome", "joão & maria", false), ("chave", "s3gr&do", true), ("tudo", "x=1&y=2", false)]
            .into_iter()
            .map(|(k, v, secreta)| (k.to_owned(), Variavel { valor: v.into(), secreta, escopo: Escopo::Ambiente, origem: "e".into(), dono: "e".into(), perdidas: vec![] }))
            .collect()
    }

    fn montar(r: &Request, esconder: bool) -> Preparado {
        let v = variaveis();
        preparar(r, &Contexto { raiz: Path::new("/ws"), linhagem: &[], variaveis: &v, segredos: &Segredos::new(), certificados: Certificados::default(), cookies: Cookies::default(), proxy: Proxy::Nenhum, esconder })
    }

    #[test]
    fn url_params_e_auth() {
        let mut r = Request::novo("get", " {{base}}/x?velho=1#f\n");
        r.params = vec![Linha::nova("n", "{{nome}}"), Linha::nova("fora", "x").desligada(true), Linha::nova("k", "{{chave}}")];
        r.auth = Auth::nova(TipoDeAuth::Chave, &[("key", "api"), ("value", "{{chave}}"), ("in", "query")]);
        let p = montar(&r, false);
        assert_eq!(p.pedido.url, "http://a.b/v1/x?n=jo%C3%A3o+%26+maria&k=s3gr%26do&api=s3gr%26do#f");
        assert_eq!(p.pedido.metodo, "GET");
        assert!(p.segredos.contains(&("chave".into(), "s3gr&do".into())));
        assert_eq!(montar(&r, true).pedido.url, "http://a.b/v1/x?n=jo%C3%A3o+%26+maria&k={{chave}}&api={{chave}}#f");
        let mut r = Request::novo("GET", "localhost:8080/a?b=c d");
        assert_eq!(montar(&r, false).pedido.url, "http://localhost:8080/a?b=c d");
        assert!(montar(&r, false).supus_http);
        r.url = "{{sumiu}}/a".into();
        assert_eq!(montar(&r, false).faltam, ["sumiu"]);
        assert!(!montar(&r, false).supus_http);
        r.auth = Auth::nova(TipoDeAuth::Bearer, &[("token", "da auth")]);
        r.headers = vec![Linha::nova("authorization", "meu")];
        assert_eq!(montar(&r, false).pedido.headers, [("authorization".to_owned(), "meu".to_owned())]);
    }

    #[test]
    fn corpos() {
        let com = |c: Corpo| montar(&Request { corpo: c, ..Request::novo("POST", "http://a") }, false);
        let p = com(Corpo::novo(Modo::Formulario, "n={{nome}}&{{tudo}}&a=b+c%26"));
        assert_eq!(p.corpo.unwrap(), "n=jo%C3%A3o+%26+maria&x=1&y=2&a=b+c%26");
        assert_eq!(http::header(&p.pedido.headers, "content-type"), Some("application/x-www-form-urlencoded"));
        let p = com(Corpo { variaveis: "{\"id\": 10000000000000000001}".into(), ..Corpo::novo(Modo::GraphQl, "query {\n x(n: \"{{nome}}\") }") });
        assert_eq!(p.corpo.unwrap(), "{\"query\":\"query {\\n x(n: \\\"joão & maria\\\") }\",\"variables\":{\"id\":10000000000000000001}}");
        let mut arq = Linha::nova("doc", "a/b \"x\".pdf");
        arq.virar_arquivo(true);
        let p = com(Corpo { modo: Modo::Partes, partes: vec![Linha::nova("n", "{{nome}}"), arq], ..Default::default() });
        assert_eq!(p.pedido.corpo.len(), 5);
        assert_eq!(p.pedido.corpo[2], Parte::Arquivo(PathBuf::from("/ws/a/b \"x\".pdf")));
        let Parte::Bytes(b) = &p.pedido.corpo[1] else { panic!() };
        assert!(String::from_utf8_lossy(b).ends_with("name=\"doc\"; filename=\"b %22x%22.pdf\"\r\nContent-Type: application/pdf\r\n\r\n"), "{}", String::from_utf8_lossy(b));
        assert!(com(Corpo::novo(Modo::Json, "")).pedido.headers.is_empty());
    }

    #[test]
    fn regras_da_resposta() {
        let r = Resposta { passos: vec![Passo { status: 201, headers: vec![("X-Id".into(), "9".into())], ..Default::default() }], corpo: br#"{"a":{"t":"abc","n":10.50},"v":[]}"#.to_vec(), total: 12.4, ..Default::default() };
        let c = |onde: &str, conta, alvo: &str| {
            let v = conferir(&[Regra { onde: onde.into(), conta, alvo: alvo.into() }], &r).remove(0);
            (v.certo, v.motivo)
        };
        assert_eq!(c("a.t", Conta::Guardar, "token"), (true, "veio abc".into()));
        assert_eq!(c("status", Conta::Igual, "201").0, true);
        assert_eq!(c("a.n", Conta::Igual, "10.5").0, true);
        assert_eq!(c("a.n", Conta::Maior, "10").0, true);
        assert_eq!(c("tempo", Conta::Menor, "10").0, false);
        assert_eq!(c("header.x-id", Conta::Contem, "9").0, true);
        assert_eq!(c("a.x", Conta::Existe, ""), (false, "a.x não veio na resposta".into()));
        assert_eq!(c("a.x", Conta::Diferente, "1").0, true);
    }
}
