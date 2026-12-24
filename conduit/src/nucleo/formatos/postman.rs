//! Postman, collection v2.0 e v2.1 e ambiente.
use super::*;

pub(super) fn importar(v: &Value, nome: &str) -> Result<Trazido, String> {
    let mut z = Trazido::novo(Formato::Postman);
    let v = if v["collection"]["item"].is_array() { &v["collection"] } else { v };
    let ou = |t: String| if t.trim().is_empty() { nome.to_owned() } else { t };
    if v["values"].is_array() && v["item"].is_null() {
        z.ambientes.push(Ambiente::novo(ou(txt(&v["name"])), variaveis(&v["values"])));
        return Ok(z);
    }
    let mut a = Avisos::default();
    let mut vars = variaveis(&v["variable"]);
    let itens = v["item"].as_array().into_iter().flatten().filter_map(|i| item(i, &mut vars, &mut a)).collect();
    let mut c = No::collection(ou(txt(&v["info"]["name"])), itens).com_origem("postman", txt(&v["info"]["_postman_id"]));
    let geral = auth(&v["auth"], &c.nome, &mut a);
    let g = c.grupo_mut().unwrap();
    g.aberto = true;
    g.variaveis = vars;
    g.auth = geral;
    if !scripts(&v["event"]).1.is_empty() {
        a.por("Script que valia para tudo não veio", &c.nome);
    }
    z.collections.push(c);
    z.avisos = a.prontos();
    Ok(z)
}

fn variaveis(v: &Value) -> Vec<Linha> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|i| (txt(if i["key"].is_null() { &i["id"] } else { &i["key"] }), i))
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, i)| Linha { secreta: i["type"] == "secret", ligada: i["disabled"] != true && i["enabled"] != false, ..Linha::nova(k, txt(&i["value"])) })
        .collect()
}

/// O texto dos scripts de antes e de depois.
fn scripts(v: &Value) -> (String, String) {
    let mut s = (String::new(), String::new());
    for e in v.as_array().into_iter().flatten().filter(|e| e["disabled"] != true) {
        let x = &e["script"]["exec"];
        let t = x.as_array().map(|l| l.iter().map(txt).collect::<Vec<_>>().join("\n")).unwrap_or_else(|| txt(x));
        let onde = if e["listen"] == "prerequest" { &mut s.0 } else { &mut s.1 };
        onde.push_str(t.trim());
    }
    s
}

fn descricao(v: &Value) -> String {
    if v.is_object() { txt(&v["content"]) } else { txt(v) }
}

fn item(v: &Value, vars: &mut Vec<Linha>, a: &mut Avisos) -> Option<No> {
    let nome = Some(txt(&v["name"])).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "Sem nome".into());
    let (antes, depois) = scripts(&v["event"]);
    if v["item"].is_array() {
        let itens = v["item"].as_array().into_iter().flatten().filter_map(|i| item(i, vars, a)).collect();
        let mut n = No::pasta(&nome, itens);
        n.grupo_mut()?.auth = auth(&v["auth"], &nome, a);
        if !antes.is_empty() || !depois.is_empty() {
            a.por("Script que valia para a pasta não veio", &nome);
        }
        return Some(n);
    }
    let p = &v["request"];
    if p.is_null() {
        return None;
    }
    let mut r = Request::novo(&p["method"].as_str().unwrap_or("GET").to_uppercase(), "");
    let u = if p.is_string() { p } else { &p["url"] };
    r.url = url(u);
    if let Some(q) = u["query"].as_array().filter(|q| !q.is_empty()) {
        // A lista manda: ela também guarda os params desligados.
        r.url = super::super::modelo::partir_url(&r.url).0;
        r.params = q
            .iter()
            .filter(|i| !txt(&i["key"]).is_empty())
            .map(|i| {
                // O Postman guarda o valor já como vai na url, e o servidor lê o `+` como espaço.
                let limpo = |t: String| super::super::modelo::decodificar(&t);
                Linha::nova(limpo(txt(&i["key"])), limpo(txt(&i["value"]))).desligada(i["disabled"] == true)
            })
            .collect();
    } else {
        r.separar_query();
    }
    let valores: Vec<(String, String)> = u["variable"].as_array().into_iter().flatten().map(|i| (txt(if i["key"].is_null() { &i["id"] } else { &i["key"] }), txt(&i["value"]))).collect();
    r.url = variaveis_do_caminho(&r.url, &valores, vars);
    r.headers = match &p["header"] {
        // Na v2.0 os headers podem vir num texto só.
        Value::String(s) => s.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| Linha::nova(k.trim(), v.trim())).collect(),
        h => linhas_de(h, "key"),
    };
    r.corpo = corpo(&p["body"], &nome, a);
    r.auth = auth(&p["auth"], &nome, a);
    r.docs = descricao(&p["description"]);
    let modo = &v["protocolProfileBehavior"];
    r.ajustes.seguir = modo["followRedirects"] != false;
    r.ajustes.conferir = modo["strictSSL"] != false;
    let (regras, sobrou) = regras_do_script(&depois);
    r.regras = regras;
    if sobrou || !antes.is_empty() {
        a.por("Script não veio, só o que cabia em regra", &nome);
    }
    r.exemplos = v["response"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e.is_object())
        .map(|e| {
            let h = e["header"].as_array().into_iter().flatten().map(|h| (txt(&h["key"]), txt(&h["value"]))).collect();
            let q = &e["originalRequest"];
            exemplo(&txt(&e["name"]), e["code"].as_u64().unwrap_or(0), &txt(&e["status"]), h, txt(&e["body"]), (q["method"].as_str().unwrap_or(&r.metodo), &url(&q["url"])))
        })
        .collect();
    Some(No::request(nome, r).com_origem("postman", txt(&v["id"])))
}

fn url(v: &Value) -> String {
    if !v.is_object() {
        return txt(v);
    }
    let crua = txt(&v["raw"]);
    if !crua.is_empty() {
        return crua;
    }
    let junta = |v: &Value, s: &str| v.as_array().map(|l| l.iter().map(|p| if p.is_object() { txt(&p["value"]) } else { txt(p) }).collect::<Vec<_>>().join(s)).unwrap_or_else(|| txt(v));
    let host = junta(&v["host"], ".");
    let esquema = txt(&v["protocol"]);
    let porta = txt(&v["port"]);
    let caminho = junta(&v["path"], "/");
    format!(
        "{}{host}{}{}{}",
        if host.starts_with("{{") && esquema.is_empty() { String::new() } else { format!("{}://", if esquema.is_empty() { "https" } else { &esquema }) },
        if porta.is_empty() { String::new() } else { format!(":{porta}") },
        if caminho.is_empty() || caminho.starts_with('/') { "" } else { "/" },
        caminho
    )
}

fn corpo(v: &Value, nome: &str, a: &mut Avisos) -> Corpo {
    if v["disabled"] == true {
        return Corpo::default();
    }
    match v["mode"].as_str().unwrap_or_default() {
        "raw" => {
            let t = txt(&v["raw"]);
            let lingua = v["options"]["raw"]["language"].as_str().unwrap_or_default();
            if t.is_empty() { Corpo::default() } else { Corpo::novo(if lingua == "json" || (lingua.is_empty() && cara_de_json(&t)) { Modo::Json } else { Modo::Texto }, t) }
        }
        "urlencoded" => {
            let l = linhas_de(&v["urlencoded"], "key");
            if l.iter().any(|l| !l.ligada) {
                a.por("Campo desligado do formulário não veio", nome);
            }
            Corpo::novo(Modo::Formulario, super::super::modelo::formulario_de(&l))
        }
        "formdata" => {
            let partes = v["formdata"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|i| {
                    let arquivo = i["type"] == "file";
                    let valores: Vec<String> = match &i["src"] {
                        Value::Array(l) if arquivo => l.iter().map(txt).collect(),
                        s if arquivo => vec![txt(s)],
                        _ => vec![txt(&i["value"])],
                    };
                    let valores = if valores.is_empty() { vec![String::new()] } else { valores };
                    valores.into_iter().map(move |x| {
                        let mut l = Linha::nova(txt(&i["key"]), x).desligada(i["disabled"] == true);
                        l.virar_arquivo(arquivo);
                        l
                    })
                })
                .collect();
            Corpo { modo: Modo::Partes, partes, ..Default::default() }
        }
        "graphql" => graphql(&v["graphql"]["query"], &v["graphql"]["variables"]),
        "file" => Corpo { modo: Modo::Arquivo, arquivo: txt(if v["file"].is_object() { &v["file"]["src"] } else { &v["file"] }), ..Default::default() },
        _ => Corpo::default(),
    }
}

fn auth(v: &Value, nome: &str, a: &mut Avisos) -> Auth {
    let Some(tipo) = v["type"].as_str() else { return Auth::default() };
    // Lista de pares na v2.1 e objeto na v2.0.
    let d = &v[tipo];
    let c = |n: &str| match d {
        Value::Array(l) => l.iter().find(|i| i["key"] == *n).map(|i| txt(&i["value"])).unwrap_or_default(),
        d => txt(&d[n]),
    };
    match tipo {
        "noauth" => Auth::nova(TipoDeAuth::Nenhuma, &[]),
        "bearer" => Auth::nova(TipoDeAuth::Bearer, &[("token", &c("token"))]),
        "basic" => Auth::nova(TipoDeAuth::Basic, &[("username", &c("username")), ("password", &c("password"))]),
        "apikey" => Auth::nova(TipoDeAuth::Chave, &[("key", &c("key")), ("value", &c("value")), ("in", if c("in") == "query" { "query" } else { "header" })]),
        "oauth2" => {
            let senha = c("grant_type").contains("password");
            let mut x = Auth::nova(TipoDeAuth::OAuth2, &[("tokenUrl", &c("accessTokenUrl")), ("clientId", &c("clientId")), ("clientSecret", &c("clientSecret")), ("scope", &c("scope"))]);
            if !["", "client_credentials", "password", "password_credentials"].contains(&c("grant_type").as_str()) {
                a.por("OAuth2 que abre o navegador virou client credentials", nome);
            }
            if senha {
                x.por("grant", "password");
                x.por("username", &c("username"));
                x.por("password", &c("password"));
            }
            if c("client_authentication") == "header" {
                x.por("clientAuth", "header");
            }
            if c("accessTokenUrl").is_empty() && !c("accessToken").is_empty() {
                return Auth::nova(TipoDeAuth::Bearer, &[("token", &c("accessToken"))]);
            }
            x
        }
        t => {
            a.por(&format!("Autenticação {t} não tem igual aqui"), nome);
            Auth::default()
        }
    }
}

fn auth_para(x: &Auth) -> Value {
    let v = |t: &str, campos: &[(&str, String)]| json!({"type": t, t: campos.iter().map(|(k, v)| json!({"key": k, "value": v, "type": "string"})).collect::<Vec<_>>()});
    let c = |n: &str| x.campo(n);
    match x.tipo() {
        TipoDeAuth::Herdar => Value::Null,
        TipoDeAuth::Nenhuma => json!({"type": "noauth"}),
        TipoDeAuth::Bearer => v("bearer", &[("token", c("token"))]),
        TipoDeAuth::Basic => v("basic", &[("username", c("username")), ("password", c("password"))]),
        TipoDeAuth::Chave => v("apikey", &[("key", c("key")), ("value", c("value")), ("in", if c("in") == "query" { "query" } else { "header" }.into())]),
        TipoDeAuth::OAuth2 => {
            let senha = c("grant") == "password";
            let mut l = vec![
                ("accessTokenUrl", c("tokenUrl")),
                ("clientId", c("clientId")),
                ("clientSecret", c("clientSecret")),
                ("scope", c("scope")),
                ("grant_type", if senha { "password_credentials" } else { "client_credentials" }.into()),
                ("client_authentication", if c("clientAuth") == "header" { "header" } else { "body" }.into()),
                ("addTokenTo", "header".into()),
            ];
            if senha {
                l.extend([("username", c("username")), ("password", c("password"))]);
            }
            v("oauth2", &l)
        }
    }
}

fn pares(v: &[Linha], codificado: bool) -> Vec<Value> {
    v.iter()
        .filter(|l| !l.vazia())
        .map(|l| {
            let valor = if codificado { l.valor.replace('%', "%25").replace('&', "%26").replace('#', "%23").replace('+', "%2B") } else { l.valor.clone() };
            let mut m = json!({"key": l.chave, "value": valor});
            if !l.ligada {
                m["disabled"] = true.into();
            }
            m
        })
        .collect()
}

fn url_para(r: &Request) -> Value {
    let ativos: Vec<Linha> = r.params.iter().filter(|l| l.ligada && !l.vazia()).cloned().collect();
    let crua = pares(&ativos, true).iter().map(|p| format!("{}={}", txt(&p["key"]), txt(&p["value"]))).collect::<Vec<_>>().join("&");
    let (esquema, resto) = r.url.split_once("://").map_or(("", r.url.as_str()), |(a, b)| (a, b));
    let (host, caminho) = resto.split_once('/').map_or((resto, None), |(h, c)| (h, Some(c)));
    let mut m = json!({"raw": format!("{}{}{crua}", r.url, if crua.is_empty() { "" } else { "?" })});
    if !esquema.is_empty() {
        m["protocol"] = esquema.into();
    }
    let (host, porta) = host.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()).map_or((host, None), |(h, p)| (h, Some(p)));
    m["host"] = if host.contains("{{") { json!([host]) } else { host.split('.').collect() };
    if let Some(p) = porta {
        m["port"] = p.into();
    }
    if let Some(c) = caminho {
        m["path"] = c.split('/').collect();
    }
    if r.params.iter().any(|l| !l.vazia()) {
        m["query"] = pares(&r.params, true).into();
    }
    m
}

fn item_para(n: &No, a: &mut Avisos) -> Value {
    let Some(r) = n.como_request() else {
        let mut m = json!({"name": n.nome, "item": n.itens().iter().map(|f| item_para(f, a)).collect::<Vec<_>>()});
        let g = n.como_grupo().unwrap();
        if !g.auth.vazia() {
            m["auth"] = auth_para(&g.auth);
        }
        if g.variaveis.iter().any(|l| !l.vazia()) {
            a.por("O Postman não tem variável de pasta", &n.nome);
        }
        return m;
    };
    let mut p = json!({"method": if r.metodo.is_empty() { "GET" } else { &r.metodo }, "header": pares(&r.headers, false), "url": url_para(r)});
    let c = &r.corpo;
    match c.modo {
        Modo::Nenhum => {}
        Modo::Json | Modo::Texto => p["body"] = json!({"mode": "raw", "raw": c.texto, "options": {"raw": {"language": if c.modo == Modo::Json { "json" } else { "text" }}}}),
        Modo::Formulario => p["body"] = json!({"mode": "urlencoded", "urlencoded": pares(&super::super::envio::campos_do_formulario(&c.texto), false)}),
        Modo::Partes => {
            let l: Vec<Value> = c
                .partes
                .iter()
                .filter(|l| !l.vazia())
                .map(|l| {
                    let mut m = if l.e_arquivo() { json!({"key": l.chave, "type": "file", "src": l.valor}) } else { json!({"key": l.chave, "value": l.valor, "type": "text"}) };
                    if !l.ligada {
                        m["disabled"] = true.into();
                    }
                    m
                })
                .collect();
            p["body"] = json!({"mode": "formdata", "formdata": l});
        }
        Modo::GraphQl => p["body"] = json!({"mode": "graphql", "graphql": {"query": c.texto, "variables": c.variaveis}}),
        Modo::Arquivo => p["body"] = json!({"mode": "file", "file": {"src": c.arquivo}}),
    }
    if !r.auth.vazia() {
        p["auth"] = auth_para(&r.auth);
    }
    if !r.docs.is_empty() {
        p["description"] = r.docs.clone().into();
    }
    let mut m = json!({"name": n.nome, "request": p.clone()});
    if !r.ajustes.seguir || !r.ajustes.conferir {
        m["protocolProfileBehavior"] = json!({"followRedirects": r.ajustes.seguir, "strictSSL": r.ajustes.conferir});
    }
    let s = script_das_regras(&r.regras, "pm");
    if !s.is_empty() {
        m["event"] = json!([{"listen": "test", "script": {"type": "text/javascript", "exec": s}}]);
    }
    m["response"] = r
        .exemplos
        .iter()
        .map(|e| {
            let h: Vec<Value> = e["response"]["headers"].as_array().into_iter().flatten().map(|h| json!({"key": h[0], "value": h[1]})).collect();
            json!({"name": e["name"], "originalRequest": p, "status": e["reason"], "code": e["status"], "header": h, "body": e["response"]["body"]})
        })
        .collect();
    m
}

pub(super) fn exportar(c: &[No], ambientes: &[Ambiente], destino: &Path, a: &mut Avisos) -> std::io::Result<()> {
    let com_segredo = |l: &Linha| if l.secreta { "secret" } else { "default" };
    let mut usados = BTreeSet::new();
    let pasta = if c.len() == 1 { destino.parent().unwrap_or(destino).to_owned() } else { destino.to_owned() };
    for x in c {
        let g = x.como_grupo().unwrap();
        let mut m = json!({
            "info": {"name": x.nome, "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json", "_exporter_id": "conduit"},
            "item": x.itens().iter().map(|f| item_para(f, a)).collect::<Vec<_>>(),
        });
        if !g.auth.vazia() {
            m["auth"] = auth_para(&g.auth);
        }
        let vars: Vec<Value> = g.variaveis.iter().filter(|l| !l.vazia()).map(|l| json!({"key": l.chave, "value": l.valor, "type": com_segredo(l), "disabled": !l.ligada})).collect();
        if !vars.is_empty() {
            m["variable"] = vars.into();
        }
        let p = if c.len() == 1 { com_extensao(destino, "json") } else { destino.join(format!("{}.postman_collection.json", arquivo_livre(&x.nome, &mut usados))) };
        gravar(&p, &arrumado(&m))?;
    }
    let mut usados = BTreeSet::new();
    for e in ambientes {
        let valores: Vec<Value> = e.valores.iter().filter(|l| !l.vazia()).map(|l| json!({"key": l.chave, "value": l.valor, "enabled": l.ligada, "type": com_segredo(l)})).collect();
        let m = json!({"id": e.id, "name": e.nome, "values": valores, "_postman_variable_scope": "environment", "_postman_exported_using": "conduit"});
        gravar(&pasta.join(format!("{}.postman_environment.json", arquivo_livre(&e.nome, &mut usados))), &arrumado(&m))?;
    }
    Ok(())
}
