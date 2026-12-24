//! Insomnia: a exportação 4, que é uma lista plana amarrada pelo `parentId`, e a 5, que já vem em
//! árvore. Escrevo a 4, que todas as versões abrem.
use super::*;
use std::collections::HashMap;

pub(super) fn importar(v: &Value, nome: &str) -> Result<Trazido, String> {
    let mut z = Trazido::novo(Formato::Insomnia);
    let mut a = Avisos::default();
    if let Some(l) = v["resources"].as_array() {
        plano(l, nome, &mut z, &mut a);
    } else if v["type"].as_str().is_some_and(|t| t.contains("insomnia.rest/")) {
        em_arvore(v, nome, &mut z, &mut a);
    } else {
        return Err("Esta exportação do Insomnia é de uma versão que não conheço.".into());
    }
    z.avisos = a.prontos();
    Ok(z)
}

fn plano(l: &[Value], nome: &str, z: &mut Trazido, a: &mut Avisos) {
    let mut filhos: HashMap<String, Vec<&Value>> = HashMap::new();
    let ids: BTreeSet<String> = l.iter().map(|r| txt(&r["_id"])).collect();
    for r in l {
        filhos.entry(txt(&r["parentId"])).or_default().push(r);
    }
    // A ordem da tela é a do metaSortKey, e não a do arquivo.
    for f in filhos.values_mut() {
        f.sort_by(|a, b| ordem(&a["metaSortKey"]).total_cmp(&ordem(&b["metaSortKey"])));
    }
    fn montar(pai: &str, filhos: &HashMap<String, Vec<&Value>>, vars: &mut Vec<Linha>, a: &mut Avisos, fundo: usize) -> Vec<No> {
        if fundo > 60 {
            return Vec::new();
        }
        filhos
            .get(pai)
            .into_iter()
            .flatten()
            .filter_map(|r| match r["_type"].as_str().unwrap_or_default() {
                "request_group" => {
                    let itens = montar(&txt(&r["_id"]), filhos, vars, a, fundo + 1);
                    Some(pasta(r, itens, a).com_origem("insomnia", txt(&r["_id"])))
                }
                "request" => Some(request(r, vars, a).com_origem("insomnia", txt(&r["_id"]))),
                "grpc_request" | "websocket_request" | "socketio_request" | "mcp_request" => {
                    a.por("Só trago HTTP, este é de outro tipo", &txt(&r["name"]));
                    None
                }
                _ => None,
            })
            .collect()
    }
    let mut raizes: Vec<(&str, String, Option<&Value>)> = l.iter().filter(|r| r["_type"] == "workspace").map(|r| ("", txt(&r["_id"]), Some(r))).collect();
    if raizes.is_empty() {
        // Sem workspace, a raiz é o pai que não veio no arquivo.
        let pais: BTreeSet<String> = l.iter().filter(|r| ["request", "request_group"].iter().any(|t| r["_type"] == *t)).map(|r| txt(&r["parentId"])).filter(|p| !ids.contains(p)).collect();
        raizes = pais.into_iter().map(|p| ("", p, None)).collect();
    }
    for (_, id, r) in raizes {
        let mut vars = Vec::new();
        // O ambiente base vale para todos. Os de baixo dele é que se escolhem.
        for base in filhos.get(&id).into_iter().flatten().filter(|r| r["_type"] == "environment") {
            let subs: Vec<&&Value> = filhos.get(&txt(&base["_id"])).into_iter().flatten().filter(|r| r["_type"] == "environment").collect();
            let nome = txt(&base["name"]);
            if subs.is_empty() && !nome.to_lowercase().starts_with("base") {
                // O Conduit 1 exportava cada ambiente assim, e repetia todos em cada collection.
                let e = Ambiente::novo(nome, ambiente(&base["data"]));
                if !z.ambientes.iter().any(|x| x.nome == e.nome && x.valores == e.valores) {
                    z.ambientes.push(e);
                }
                continue;
            }
            vars.extend(ambiente(&base["data"]));
            for s in subs {
                z.ambientes.push(Ambiente::novo(txt(&s["name"]), ambiente(&s["data"])));
            }
        }
        let itens = montar(&id, &filhos, &mut vars, a, 0);
        if itens.is_empty() && vars.is_empty() {
            continue;
        }
        let n = r.map(|r| txt(&r["name"])).filter(|n| !n.is_empty()).unwrap_or_else(|| nome.into());
        z.collections.push(collection(n, itens, vars, r.map(|r| &r["authentication"]), a).com_origem("insomnia", id));
    }
}

fn em_arvore(v: &Value, nome: &str, z: &mut Trazido, a: &mut Avisos) {
    let n = Some(txt(&v["name"])).filter(|n| !n.is_empty()).unwrap_or_else(|| nome.into());
    let e = &v["environments"];
    let mut vars = ambiente(&e["data"]);
    for s in e["subEnvironments"].as_array().into_iter().flatten() {
        z.ambientes.push(Ambiente::novo(txt(&s["name"]), ambiente(&s["data"])));
    }
    if v["type"].as_str().is_some_and(|t| t.starts_with("environment.")) {
        if !vars.is_empty() {
            z.ambientes.insert(0, Ambiente::novo(n, vars));
        }
        return;
    }
    fn montar(l: &Value, vars: &mut Vec<Linha>, a: &mut Avisos) -> Vec<No> {
        let mut l: Vec<&Value> = l.as_array().into_iter().flatten().collect();
        l.sort_by(|a, b| ordem(&a["meta"]["sortKey"]).total_cmp(&ordem(&b["meta"]["sortKey"])));
        l.into_iter()
            .filter_map(|r| {
                let id = txt(&r["meta"]["id"]);
                if r["children"].is_array() || (r["method"].is_null() && r["url"].is_null()) {
                    let itens = montar(&r["children"], vars, a);
                    return Some(pasta(r, itens, a).com_origem("insomnia", id));
                }
                if r["method"].is_null() {
                    a.por("Só trago HTTP, este é de outro tipo", &txt(&r["name"]));
                    return None;
                }
                Some(request(r, vars, a).com_origem("insomnia", id))
            })
            .collect()
    }
    let itens = montar(&v["collection"], &mut vars, a);
    z.collections.push(collection(n, itens, vars, None, a));
}

fn ordem(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.)
}

fn collection(nome: String, itens: Vec<No>, vars: Vec<Linha>, x: Option<&Value>, a: &mut Avisos) -> No {
    let mut n = No::collection(nome, itens);
    let nome = n.nome.clone();
    let g = n.grupo_mut().unwrap();
    g.aberto = true;
    g.variaveis = vars;
    if let Some(x) = x {
        g.auth = auth(x, &nome, a);
    }
    n
}

fn pasta(r: &Value, itens: Vec<No>, a: &mut Avisos) -> No {
    let nome = Some(txt(&r["name"])).filter(|n| !n.is_empty()).unwrap_or_else(|| "Sem nome".into());
    let mut n = No::pasta(&nome, itens);
    let g = n.grupo_mut().unwrap();
    g.variaveis = ambiente(&r["environment"]);
    g.auth = auth(&r["authentication"], &nome, a);
    let h = pares(&r["headers"], &nome, a);
    if !h.is_empty() {
        a.por("Os headers da pasta foram copiados para cada request", &nome);
        espalhar_headers(&mut n, &h);
    }
    if [&r["preRequestScript"], &r["afterResponseScript"], &r["scripts"]["preRequest"], &r["scripts"]["afterResponse"]].iter().any(|s| !txt(s).trim().is_empty()) {
        a.por("Script que valia para a pasta não veio", &nome);
    }
    n
}

/// `{api: {url: x}}` vira `api.url`, que é como os requests usam.
fn ambiente(v: &Value) -> Vec<Linha> {
    fn ir(v: &Value, antes: &str, l: &mut Vec<Linha>) {
        for (k, x) in v.as_object().into_iter().flatten() {
            let nome = if antes.is_empty() { k.clone() } else { format!("{antes}.{k}") };
            if x.as_object().is_some_and(|m| !m.is_empty()) {
                ir(x, &nome, l);
            } else {
                l.push(Linha::nova(nome, trocar(&txt(x)).0));
            }
        }
    }
    let mut l = Vec::new();
    ir(v, "", &mut l);
    l
}

/// Traduz `{{ _.nome }}` e as etiquetas simples. Diz se sobrou uma que não conheço.
fn trocar(t: &str) -> (String, bool) {
    static VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\{\{\s*(?:_\.)?([\w$][\w.$-]*)\s*\}\}|\{\{\s*_\[\s*(?:'([^']+)'|"([^"]+)")\s*\]\s*\}\}"#).unwrap());
    static ETIQUETA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{%-?\s*(\w+)\s*(.*?)-?%\}").unwrap());
    if !t.contains('{') {
        return (t.into(), false);
    }
    let t = VAR.replace_all(t, |c: &regex::Captures| format!("{{{{{}}}}}", c.get(1).or(c.get(2)).or(c.get(3)).unwrap().as_str()));
    let mut sobrou = false;
    let t = ETIQUETA.replace_all(&t, |c: &regex::Captures| {
        let resto = c[2].to_lowercase();
        match &c[1] {
            "uuid" => "{{$guid}}".to_owned(),
            "timestamp" => "{{$timestamp}}".into(),
            "now" if resto.contains("unix") || resto.contains("millis") => "{{$timestamp}}".into(),
            "now" => "{{$isoTimestamp}}".into(),
            _ => {
                sobrou = true;
                c[0].to_owned()
            }
        }
    });
    (t.into_owned(), sobrou)
}

fn tx(v: &Value, nome: &str, a: &mut Avisos) -> String {
    let (t, sobrou) = trocar(&txt(v));
    if sobrou {
        a.por("Etiqueta {% %} sem igual aqui, ficou no texto", nome);
    }
    t
}

fn pares(v: &Value, nome: &str, a: &mut Avisos) -> Vec<Linha> {
    v.as_array().into_iter().flatten().filter(|p| !txt(&p["name"]).is_empty()).map(|p| Linha::nova(tx(&p["name"], nome, a), tx(&p["value"], nome, a)).desligada(p["disabled"] == true)).collect()
}

fn request(v: &Value, vars: &mut Vec<Linha>, a: &mut Avisos) -> No {
    let nome = Some(txt(&v["name"])).filter(|n| !n.is_empty()).unwrap_or_else(|| "Sem nome".into());
    let mut r = Request::novo(&v["method"].as_str().unwrap_or("GET").to_uppercase(), &tx(&v["url"], &nome, a));
    r.separar_query();
    r.params.extend(pares(&v["parameters"], &nome, a));
    let valores: Vec<(String, String)> = v["pathParameters"].as_array().into_iter().flatten().map(|p| (txt(&p["name"]), trocar(&txt(&p["value"])).0)).collect();
    r.url = variaveis_do_caminho(&r.url, &valores, vars);
    r.headers = pares(&v["headers"], &nome, a);
    r.corpo = corpo(&v["body"], &nome, a);
    r.auth = auth(&v["authentication"], &nome, a);
    r.docs = txt(if v["description"].is_null() { &v["meta"]["description"] } else { &v["description"] });
    r.ajustes.seguir = v["settingFollowRedirects"] != "off" && v["settings"]["followRedirects"] != "off";
    let depois = txt(if v["afterResponseScript"].is_null() { &v["scripts"]["afterResponse"] } else { &v["afterResponseScript"] });
    let antes = txt(if v["preRequestScript"].is_null() { &v["scripts"]["preRequest"] } else { &v["preRequestScript"] });
    let (regras, sobrou) = regras_do_script(&depois);
    r.regras = regras;
    if sobrou || !antes.trim().is_empty() {
        a.por("Script não veio, só o que cabia em regra", &nome);
    }
    No::request(nome, r)
}

fn corpo(v: &Value, nome: &str, a: &mut Avisos) -> Corpo {
    let tipo = v["mimeType"].as_str().unwrap_or_default().to_lowercase();
    let texto = tx(&v["text"], nome, a);
    if tipo.contains("urlencoded") && v["params"].is_array() {
        return Corpo::novo(Modo::Formulario, super::super::modelo::formulario_de(&pares(&v["params"], nome, a)));
    }
    if tipo.contains("multipart") {
        let partes = v["params"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| !txt(&p["name"]).is_empty())
            .map(|p| {
                let arquivo = p["type"] == "file";
                let mut l = Linha::nova(tx(&p["name"], nome, a), tx(if arquivo { &p["fileName"] } else { &p["value"] }, nome, a)).desligada(p["disabled"] == true);
                l.virar_arquivo(arquivo);
                l
            })
            .collect();
        return Corpo { modo: Modo::Partes, partes, ..Default::default() };
    }
    if !txt(&v["fileName"]).is_empty() {
        return Corpo { modo: Modo::Arquivo, arquivo: txt(&v["fileName"]), ..Default::default() };
    }
    if tipo.contains("graphql") {
        // O texto é o JSON inteiro que vai no corpo.
        if let Ok(j) = serde_json::from_str::<Value>(&texto) {
            return graphql(&j["query"], &j["variables"]);
        }
    }
    if texto.is_empty() {
        return Corpo::default();
    }
    Corpo::novo(if tipo.contains("json") || (tipo.is_empty() && cara_de_json(&texto)) { Modo::Json } else { Modo::Texto }, texto)
}

fn auth(v: &Value, nome: &str, a: &mut Avisos) -> Auth {
    let Some(tipo) = v["type"].as_str() else { return Auth::default() };
    if v["disabled"] == true {
        return Auth::nova(TipoDeAuth::Nenhuma, &[]);
    }
    let mut c = |n: &str| tx(&v[n], nome, a);
    match tipo {
        "none" => Auth::nova(TipoDeAuth::Nenhuma, &[]),
        "bearer" => Auth::nova(TipoDeAuth::Bearer, &[("token", &c("token"))]),
        "basic" => Auth::nova(TipoDeAuth::Basic, &[("username", &c("username")), ("password", &c("password"))]),
        "apikey" => {
            let onde = c("addTo");
            Auth::nova(TipoDeAuth::Chave, &[("key", &c("key")), ("value", &c("value")), ("in", if onde.contains("query") { "query" } else if onde.contains("cookie") { "cookie" } else { "header" })])
        }
        "oauth2" => {
            let mut x = Auth::nova(TipoDeAuth::OAuth2, &[("tokenUrl", &c("accessTokenUrl")), ("clientId", &c("clientId")), ("clientSecret", &c("clientSecret")), ("scope", &c("scope"))]);
            for (de, para) in [("audience", "audience"), ("tokenPrefix", "prefix")] {
                let t = c(de);
                if !t.is_empty() {
                    x.por(para, &t);
                }
            }
            if v["credentialsInBody"] == false {
                x.por("clientAuth", "header");
            }
            match v["grantType"].as_str().unwrap_or("client_credentials") {
                "client_credentials" => {}
                "password" => {
                    x.por("grant", "password");
                    x.por("username", &c("username"));
                    x.por("password", &c("password"));
                }
                _ => a.por("OAuth2 que abre o navegador virou client credentials", nome),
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
    let c = |n: &str| x.campo(n);
    match x.tipo() {
        TipoDeAuth::Herdar => json!({}),
        TipoDeAuth::Nenhuma => json!({"type": "none"}),
        TipoDeAuth::Bearer => json!({"type": "bearer", "token": c("token")}),
        TipoDeAuth::Basic => json!({"type": "basic", "username": c("username"), "password": c("password")}),
        TipoDeAuth::Chave => json!({"type": "apikey", "key": c("key"), "value": c("value"), "addTo": match c("in").as_str() { "query" => "queryParams", "cookie" => "cookie", _ => "header" }}),
        TipoDeAuth::OAuth2 => {
            let mut m = json!({
                "type": "oauth2", "grantType": if c("grant") == "password" { "password" } else { "client_credentials" }, "accessTokenUrl": c("tokenUrl"),
                "clientId": c("clientId"), "clientSecret": c("clientSecret"), "scope": c("scope"), "credentialsInBody": c("clientAuth") != "header",
            });
            for (de, para) in [("audience", "audience"), ("prefix", "tokenPrefix"), ("username", "username"), ("password", "password")] {
                if !c(de).is_empty() {
                    m[para] = c(de).into();
                }
            }
            m
        }
    }
}

struct Saida {
    recursos: Vec<Value>,
    agora: i64,
}

impl Saida {
    fn por(&mut self, prefixo: &str, tipo: &str, pai: Value, mut m: Value) -> String {
        let id = format!("{prefixo}_conduit{:04}", self.recursos.len() + 1);
        let o = m.as_object_mut().unwrap();
        for (k, v) in [("_id", Value::from(id.clone())), ("_type", tipo.into()), ("parentId", pai), ("created", self.agora.into()), ("modified", self.agora.into())] {
            o.insert(k.into(), v);
        }
        self.recursos.push(m);
        id
    }

    fn no(&mut self, n: &No, pai: &str, lugar: usize) {
        let Some(r) = n.como_request() else {
            let g = n.como_grupo().unwrap();
            let id = self.por("fld", "request_group", pai.into(), json!({"name": n.nome, "metaSortKey": lugar, "authentication": auth_para(&g.auth), "environment": valores(&g.variaveis)}));
            for (i, f) in n.itens().iter().enumerate() {
                self.no(f, &id, i);
            }
            return;
        };
        let lista = |v: &[Linha]| -> Vec<Value> { v.iter().filter(|l| !l.vazia()).map(|l| json!({"name": l.chave, "value": l.valor, "disabled": !l.ligada})).collect() };
        let c = &r.corpo;
        let tipo = r.headers.iter().find(|h| h.ligada && h.chave.eq_ignore_ascii_case("content-type")).map(|h| h.valor.clone());
        let corpo = match c.modo {
            Modo::Nenhum => json!({}),
            Modo::Json => json!({"mimeType": "application/json", "text": c.texto}),
            Modo::Texto => json!({"mimeType": tipo.unwrap_or_else(|| "text/plain".into()), "text": c.texto}),
            Modo::Formulario => json!({"mimeType": "application/x-www-form-urlencoded", "params": lista(&super::super::envio::campos_do_formulario(&c.texto))}),
            Modo::Partes => {
                let l: Vec<Value> = c
                    .partes
                    .iter()
                    .filter(|l| !l.vazia())
                    .map(|l| if l.e_arquivo() { json!({"name": l.chave, "type": "file", "fileName": l.valor, "disabled": !l.ligada}) } else { json!({"name": l.chave, "value": l.valor, "disabled": !l.ligada}) })
                    .collect();
                json!({"mimeType": "multipart/form-data", "params": l})
            }
            Modo::GraphQl => {
                let mut q = json!({"query": c.texto});
                let v = variaveis_do_graphql(c);
                if !v.is_null() {
                    q["variables"] = v;
                }
                json!({"mimeType": "application/graphql", "text": q.to_string()})
            }
            Modo::Arquivo => json!({"mimeType": tipo.unwrap_or_else(|| "application/octet-stream".into()), "fileName": c.arquivo}),
        };
        let mut m = json!({
            "name": n.nome, "method": if r.metodo.is_empty() { "GET" } else { &r.metodo }, "url": r.url, "description": r.docs, "headers": lista(&r.headers),
            "parameters": lista(&r.params), "authentication": auth_para(&r.auth), "body": corpo, "metaSortKey": lugar,
        });
        if !r.ajustes.seguir {
            m["settingFollowRedirects"] = "off".into();
        }
        let s = script_das_regras(&r.regras, "insomnia");
        if !s.is_empty() {
            m["afterResponseScript"] = s.join("\n").into();
        }
        self.por("req", "request", pai.into(), m);
    }
}

fn valores(v: &[Linha]) -> Value {
    let mut m = json!({});
    for l in v.iter().filter(|l| l.ligada && !l.vazia()) {
        // O nome com ponto volta a ser um objeto dentro do outro.
        let mut aqui = &mut m;
        let partes: Vec<&str> = l.chave.split('.').collect();
        for p in &partes[..partes.len() - 1] {
            if !aqui[*p].is_object() {
                aqui[*p] = json!({});
            }
            aqui = &mut aqui[*p];
        }
        aqui[*partes.last().unwrap()] = l.valor.clone().into();
    }
    m
}

pub(super) fn exportar(c: &[No], ambientes: &[Ambiente], destino: &Path, _: &mut Avisos) -> std::io::Result<()> {
    let mut s = Saida { recursos: Vec::new(), agora: super::super::modelo::agora_ms() };
    for x in c {
        let raiz = s.por("wrk", "workspace", Value::Null, json!({"name": x.nome, "scope": "collection", "authentication": auth_para(&x.como_grupo().unwrap().auth)}));
        let base = s.por("env", "environment", raiz.clone().into(), json!({"name": "Base Environment", "data": valores(&x.como_grupo().unwrap().variaveis)}));
        for (i, e) in ambientes.iter().enumerate() {
            s.por("env", "environment", base.clone().into(), json!({"name": e.nome, "data": valores(&e.valores), "metaSortKey": i}));
        }
        for (i, f) in x.itens().iter().enumerate() {
            s.no(f, &raiz, i);
        }
    }
    let m = json!({"_type": "export", "__export_format": 4, "__export_date": chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S.000Z").to_string(), "__export_source": "conduit", "resources": s.recursos});
    gravar(&com_extensao(destino, "json"), &arrumado(&m))
}
