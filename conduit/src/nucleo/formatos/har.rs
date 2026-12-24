//! HAR, o que o navegador salva da aba Rede. Fica o que é chamada de API: imagem, estilo e script
//! da página saem. Token e cookie vão para variáveis secretas, porque são da sessão de alguém.
use super::*;

pub(super) fn importar(v: &Value, nome: &str) -> Result<Trazido, String> {
    let mut z = Trazido::novo(Formato::Har);
    let mut a = Avisos::default();
    let mut vars: Vec<Linha> = Vec::new();
    let mut grupos: Vec<(String, Vec<No>)> = Vec::new();
    let mut vistos = BTreeSet::new();
    let mut fora = 0;
    for e in v["log"]["entries"].as_array().into_iter().flatten() {
        let (p, s) = (&e["request"], &e["response"]);
        let url = txt(&p["url"]);
        let tipo = s["content"]["mimeType"].as_str().unwrap_or_default().to_lowercase();
        let recurso = e["_resourceType"].as_str().unwrap_or_default();
        let de_pagina = ["image", "stylesheet", "script", "font", "media", "manifest", "websocket", "preflight"].contains(&recurso) || ["image/", "font/", "text/css", "javascript", "audio/", "video/", "wasm"].iter().any(|t| tipo.contains(t));
        if !url.starts_with("http") || de_pagina || p["method"] == "OPTIONS" {
            fora += 1;
            continue;
        }
        if !vistos.insert((txt(&p["method"]), url.clone(), txt(&p["postData"]["text"]))) {
            continue;
        }
        let mut r = Request::novo(p["method"].as_str().unwrap_or("GET"), &url);
        r.separar_query();
        for h in p["headers"].as_array().into_iter().flatten() {
            let (k, x) = (txt(&h["name"]), txt(&h["value"]));
            let b = k.to_lowercase();
            // O que é do navegador, ou que o envio monta sozinho.
            if b.starts_with(':') || b.starts_with("sec-") || ["host", "content-length", "connection", "accept-encoding", "accept-language", "user-agent", "dnt", "pragma", "cache-control", "priority", "te", "referer", "origin", "upgrade-insecure-requests", "if-none-match", "if-modified-since"].contains(&b.as_str()) {
                continue;
            }
            match b.as_str() {
                "authorization" => {
                    let (esquema, token) = x.split_once(' ').unwrap_or(("", &x));
                    let var = segredo(&mut vars, "token", token);
                    if esquema.eq_ignore_ascii_case("bearer") { r.auth = Auth::nova(TipoDeAuth::Bearer, &[("token", &var)]) } else { r.headers.push(Linha::nova(k, format!("{esquema} {var}").trim())) }
                }
                "cookie" => {
                    let var = segredo(&mut vars, "cookie", &x);
                    r.headers.push(Linha::nova(k, var));
                }
                _ => r.headers.push(Linha::nova(k, x)),
            }
        }
        let c = &p["postData"];
        let (t, tipo) = (txt(&c["text"]), c["mimeType"].as_str().unwrap_or_default().to_lowercase());
        if tipo.contains("multipart") {
            a.por("Formulário com arquivo veio sem o conteúdo", &url);
            r.headers.retain(|h| !h.chave.eq_ignore_ascii_case("content-type"));
            r.corpo = Corpo { modo: Modo::Partes, partes: linhas_de(&c["params"], "name"), ..Default::default() };
        } else if tipo.contains("urlencoded") {
            r.corpo = Corpo::novo(Modo::Formulario, if t.is_empty() { super::super::modelo::formulario_de(&linhas_de(&c["params"], "name")) } else { t });
        } else if !t.is_empty() {
            let j: Value = serde_json::from_str(&t).unwrap_or_default();
            r.corpo = if j["query"].as_str().is_some_and(|q| q.contains('{')) && j["operationName"].is_null() { graphql(&j["query"], &j["variables"]) } else { Corpo::novo(if tipo.contains("json") || cara_de_json(&t) { Modo::Json } else { Modo::Texto }, t) };
        }
        let resto = url.split("://").nth(1).unwrap_or_default();
        let (host, caminho) = resto.split_once('/').unwrap_or((resto, ""));
        let titulo = format!("/{}", caminho.split(['?', '#']).next().unwrap_or_default());
        let n = No::request(titulo, r);
        match grupos.iter_mut().find(|(g, _)| g == host) {
            Some((_, l)) => l.push(n),
            None => grupos.push((host.into(), vec![n])),
        }
    }
    if grupos.is_empty() {
        return Err("O HAR não tem nenhuma chamada de API, só arquivos da página.".into());
    }
    if fora > 0 {
        a.por(&format!("{} da página ficaram de fora", plural(fora, "arquivo", "arquivos")), "");
    }
    if vars.iter().any(|l| l.secreta) {
        a.por("Token e cookie do navegador foram para variáveis secretas da collection", "");
    }
    let itens = if grupos.len() == 1 { grupos.pop().unwrap().1 } else { grupos.into_iter().map(|(g, l)| No::pasta(g, l)).collect() };
    let mut c = No::collection(nome, itens);
    c.grupo_mut().unwrap().aberto = true;
    c.grupo_mut().unwrap().variaveis = vars;
    z.collections.push(c);
    z.avisos = a.prontos();
    Ok(z)
}

/// Guarda o valor numa variável secreta e devolve a marca dela.
fn segredo(vars: &mut Vec<Linha>, base: &str, valor: &str) -> String {
    let nome = vars.iter().find(|l| l.valor == valor && l.chave.starts_with(base)).map(|l| l.chave.clone()).unwrap_or_else(|| {
        let nome = (1..).map(|n| if n == 1 { base.to_owned() } else { format!("{base}{n}") }).find(|n| !vars.iter().any(|l| l.chave == *n)).unwrap();
        vars.push(Linha::segredo(nome.as_str(), valor));
        nome
    });
    format!("{{{{{nome}}}}}")
}
