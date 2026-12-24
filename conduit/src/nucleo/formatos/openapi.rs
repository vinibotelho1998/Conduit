//! OpenAPI 3 e Swagger 2. A descrição fala do contrato, e não de chamadas prontas: cada operação
//! vira um request já preenchido, o servidor vira `{{baseUrl}}` e o parâmetro do caminho vira
//! variável.
use super::*;
use serde_json::Map;

const METODOS: [&str; 8] = ["get", "post", "put", "patch", "delete", "head", "options", "trace"];

struct Spec<'a> {
    v: &'a Value,
}

impl<'a> Spec<'a> {
    /// Segue o `$ref` dentro do próprio arquivo.
    fn ver(&self, n: &'a Value) -> &'a Value {
        let mut n = n;
        for _ in 0..20 {
            let Some(r) = n["$ref"].as_str() else { return n };
            let Some(p) = r.strip_prefix('#') else { return &Value::Null };
            n = self.v.pointer(&super::super::modelo::decodificar(&p.replace('+', "%2B"))).unwrap_or(&Value::Null);
        }
        &Value::Null
    }

    /// Um valor de exemplo para o esquema, para o request nascer pronto para usar.
    fn exemplo(&self, e: &'a Value, vistos: &mut Vec<&'a str>) -> Value {
        if let Some(r) = e["$ref"].as_str() {
            if vistos.contains(&r) {
                return Value::Null;
            }
            vistos.push(r);
            let x = self.exemplo(self.ver(e), vistos);
            vistos.pop();
            return x;
        }
        if vistos.len() > 12 || !e.is_object() {
            return Value::Null;
        }
        for k in ["example", "default", "const"] {
            if !e[k].is_null() {
                return e[k].clone();
            }
        }
        for k in ["examples", "enum"] {
            if let Some(x) = e[k].as_array().and_then(|l| l.first()) {
                return x.clone();
            }
        }
        if let Some(l) = e["allOf"].as_array() {
            let mut m = Map::new();
            for x in l {
                match self.exemplo(x, vistos) {
                    Value::Object(o) => m.extend(o),
                    x if l.len() == 1 => return x,
                    _ => {}
                }
            }
            m.extend(self.objeto(e, vistos));
            return m.into();
        }
        for k in ["oneOf", "anyOf"] {
            if let Some(x) = e[k].as_array().and_then(|l| l.iter().find(|x| x["type"] != "null")) {
                return self.exemplo(x, vistos);
            }
        }
        // Na 3.1 o tipo pode ser uma lista, como texto ou nulo.
        let tipo = e["type"].as_str().or_else(|| e["type"].as_array()?.iter().filter_map(Value::as_str).find(|t| *t != "null")).unwrap_or_default();
        match tipo {
            "array" => match self.exemplo(&e["items"], vistos) {
                Value::Null => json!([]),
                x => json!([x]),
            },
            "integer" | "number" => if e["minimum"].is_number() { e["minimum"].clone() } else { 0.into() },
            "boolean" => false.into(),
            "string" => match e["format"].as_str().unwrap_or_default() {
                "date" => "2026-01-01",
                "date-time" => "2026-01-01T00:00:00Z",
                "uuid" => "00000000-0000-4000-8000-000000000000",
                "email" => "nome@exemplo.com",
                "uri" | "url" => "https://exemplo.com",
                _ => "",
            }
            .into(),
            _ if tipo == "object" || e["properties"].is_object() => self.objeto(e, vistos).into(),
            _ => Value::Null,
        }
    }

    fn objeto(&self, e: &'a Value, vistos: &mut Vec<&'a str>) -> Map<String, Value> {
        // O que é só de leitura não se manda.
        e["properties"].as_object().into_iter().flatten().filter(|(_, x)| self.ver(x)["readOnly"] != true).map(|(k, x)| (k.clone(), self.exemplo(x, vistos))).collect()
    }

    /// O exemplo escrito na descrição, ou um inventado pelo esquema.
    fn do_conteudo(&self, c: &'a Value) -> (Value, bool) {
        if !c["example"].is_null() {
            return (c["example"].clone(), true);
        }
        if let Some(x) = c["examples"].as_object().and_then(|m| m.values().next()).map(|x| self.ver(x)).filter(|x| !x["value"].is_null()) {
            return (x["value"].clone(), true);
        }
        (self.exemplo(&c["schema"], &mut Vec::new()), false)
    }

    /// Junta as propriedades de um esquema, inclusive as que vêm por `allOf`.
    fn propriedades(&self, e: &'a Value, fundo: usize) -> Vec<(&'a String, &'a Value)> {
        let e = self.ver(e);
        let mut v: Vec<(&String, &Value)> = Vec::new();
        if fundo < 8 {
            for x in e["allOf"].as_array().into_iter().flatten() {
                v.extend(self.propriedades(x, fundo + 1));
            }
        }
        v.extend(e["properties"].as_object().into_iter().flatten().map(|(k, x)| (k, self.ver(x))));
        v
    }
}

/// Um valor de exemplo como texto de um campo só.
fn plano(v: &Value) -> String {
    match v {
        Value::Array(l) => l.first().map(plano).unwrap_or_default(),
        Value::Object(m) if m.is_empty() => String::new(),
        v => txt(v),
    }
}

fn por_variavel(vars: &mut Vec<Linha>, l: Linha) {
    match vars.iter_mut().find(|v| v.chave == l.chave) {
        Some(v) if v.valor.is_empty() => v.valor = l.valor,
        Some(_) => {}
        None => vars.push(l),
    }
}

/// O esquema de segurança como autenticação, com as variáveis que ele pede.
fn auth(s: &Spec, nome: &str, vars: &mut Vec<Linha>, a: &mut Avisos) -> Option<Auth> {
    let x = &s.v["components"]["securitySchemes"][nome];
    let x = s.ver(if x.is_null() { &s.v["securityDefinitions"][nome] } else { x });
    let segredo = |vars: &mut Vec<Linha>, n: &str| por_variavel(vars, Linha::segredo(n, ""));
    let tipo = x["type"].as_str()?.to_lowercase();
    let esquema = x["scheme"].as_str().unwrap_or_default().to_lowercase();
    Some(match (tipo.as_str(), esquema.as_str()) {
        ("basic", _) | ("http", "basic") => {
            por_variavel(vars, Linha::nova("usuario", ""));
            segredo(vars, "senha");
            Auth::nova(TipoDeAuth::Basic, &[("username", "{{usuario}}"), ("password", "{{senha}}")])
        }
        ("http", "bearer") | ("openidconnect", _) => {
            segredo(vars, "token");
            Auth::nova(TipoDeAuth::Bearer, &[("token", "{{token}}")])
        }
        ("apikey", _) => {
            segredo(vars, "apiKey");
            Auth::nova(TipoDeAuth::Chave, &[("key", x["name"].as_str().unwrap_or("X-Api-Key")), ("value", "{{apiKey}}"), ("in", x["in"].as_str().unwrap_or("header"))])
        }
        ("oauth2", _) => {
            let f = &x["flows"];
            let (fluxo, senha) = if f["clientCredentials"].is_object() { (&f["clientCredentials"], false) } else if f["password"].is_object() { (&f["password"], true) } else if f.is_object() { (f.as_object()?.values().next()?, false) } else { (x, x["flow"] == "password") };
            let url = txt(&fluxo["tokenUrl"]);
            if url.is_empty() {
                segredo(vars, "token");
                a.por("OAuth2 que abre o navegador virou um token para você colar", nome);
                return Some(Auth::nova(TipoDeAuth::Bearer, &[("token", "{{token}}")]));
            }
            let url = if url.starts_with('/') { format!("{{{{baseUrl}}}}{url}") } else { url };
            let escopos = fluxo["scopes"].as_object().map(|m| m.keys().cloned().collect::<Vec<_>>().join(" ")).unwrap_or_default();
            por_variavel(vars, Linha::nova("clientId", ""));
            segredo(vars, "clientSecret");
            let mut o = Auth::nova(TipoDeAuth::OAuth2, &[("tokenUrl", &url), ("clientId", "{{clientId}}"), ("clientSecret", "{{clientSecret}}"), ("scope", &escopos)]);
            if senha {
                por_variavel(vars, Linha::nova("usuario", ""));
                segredo(vars, "senha");
                o.por("grant", "password");
                o.por("username", "{{usuario}}");
                o.por("password", "{{senha}}");
            }
            o
        }
        _ => {
            a.por(&format!("Autenticação {tipo} {esquema} não tem igual aqui"), nome);
            return None;
        }
    })
}

/// O primeiro esquema pedido. Uma lista vazia quer dizer que é aberto.
fn pedido_de_seguranca(v: &Value) -> Option<Option<String>> {
    let l = v.as_array()?;
    Some(l.iter().filter_map(Value::as_object).find_map(|m| m.keys().next().cloned()))
}

pub(super) fn importar(v: &Value, nome: &str) -> Result<Trazido, String> {
    let mut z = Trazido::novo(Formato::OpenApi);
    let mut a = Avisos::default();
    let s = Spec { v };
    let mut vars = vec![Linha::nova("baseUrl", "")];

    // Servidores: o primeiro vale para a collection, e com mais de um cada um vira um ambiente.
    let mut servidores: Vec<(String, String)> = v["servers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let mut u = txt(&x["url"]);
            for (k, d) in x["variables"].as_object().into_iter().flatten() {
                u = u.replace(&format!("{{{k}}}"), &txt(&d["default"]));
            }
            (u.trim_end_matches('/').to_owned(), txt(&x["description"]))
        })
        .collect();
    if let Some(h) = v["host"].as_str() {
        let base = txt(&v["basePath"]);
        servidores = v["schemes"].as_array().map(|l| l.iter().map(txt).collect()).unwrap_or_else(|| vec!["https".to_owned()]).iter().rev().take(1).map(|e| (format!("{e}://{h}{}", base.trim_end_matches('/')), String::new())).collect();
    }
    for (u, _) in &mut servidores {
        if !u.contains("://") {
            a.por("O servidor da descrição não tem endereço completo, confira a variável baseUrl", "");
            *u = format!("http://localhost{}{u}", if u.is_empty() || u.starts_with('/') { "" } else { "/" });
        }
    }
    if let Some((u, _)) = servidores.first() {
        vars[0].valor = u.clone();
    } else {
        a.por("A descrição não diz o servidor, preencha a variável baseUrl", "");
    }
    if servidores.len() > 1 {
        for (u, d) in &servidores {
            let nome = if d.is_empty() { u.split("://").nth(1).unwrap_or(u).to_owned() } else { d.lines().next().unwrap_or_default().chars().take(60).collect() };
            z.ambientes.push(Ambiente::novo(nome, vec![Linha::nova("baseUrl", u.as_str())]));
        }
    }

    // A autenticação de todos é a pedida no topo, ou a primeira que alguma operação pede.
    let operacoes = || v["paths"].as_object().into_iter().flatten().map(|(r, c)| (r, s.ver(c))).flat_map(|(r, c)| c.as_object().into_iter().flatten().filter(|(m, _)| METODOS.contains(&m.to_lowercase().as_str())).map(move |(m, o)| (r, c, m, o)));
    let topo = pedido_de_seguranca(&v["security"]).flatten();
    let geral = topo.clone().or_else(|| operacoes().find_map(|(_, _, _, o)| pedido_de_seguranca(&o["security"]).flatten()));
    let auth_geral = geral.as_deref().and_then(|n| auth(&s, n, &mut vars, &mut a)).unwrap_or_default();

    let mut grupos: Vec<(String, Vec<No>)> = v["tags"].as_array().into_iter().flatten().map(|t| (txt(&t["name"]), Vec::new())).collect();
    let total = operacoes().count();
    let tem_tag = operacoes().any(|(_, _, _, o)| o["tags"][0].is_string());
    for (rota, comum, metodo, o) in operacoes() {
        let grupo = if tem_tag { o["tags"][0].as_str().unwrap_or("Outros").to_owned() } else if total > 15 { rota.split('/').find(|p| !p.is_empty() && !p.starts_with('{')).unwrap_or("Outros").to_owned() } else { String::new() };
        let mut n = operacao(&s, rota, comum, metodo, o, &mut vars, &mut a);
        let r = n.request_mut().unwrap();
        r.auth = match pedido_de_seguranca(&o["security"]) {
            Some(None) => Auth::nova(TipoDeAuth::Nenhuma, &[]),
            None if topo.is_none() && geral.is_some() => Auth::nova(TipoDeAuth::Nenhuma, &[]),
            Some(Some(x)) if Some(&x) != geral.as_ref() => auth(&s, &x, &mut vars, &mut a).unwrap_or_default(),
            _ => Auth::default(),
        };
        match grupos.iter_mut().find(|(g, _)| *g == grupo) {
            Some((_, l)) => l.push(n),
            None => grupos.push((grupo, vec![n])),
        }
    }
    let mut itens = Vec::new();
    for (g, l) in grupos.into_iter().filter(|(_, l)| !l.is_empty()) {
        if g.is_empty() { itens.extend(l) } else { itens.push(No::pasta(g, l)) }
    }
    if itens.is_empty() {
        return Err("A descrição não tem nenhuma operação.".into());
    }
    // Uma pasta só não separa nada.
    if itens.len() == 1 && !itens[0].e_request() {
        itens = std::mem::take(&mut itens[0].grupo_mut().unwrap().itens);
    }
    let titulo = Some(txt(&v["info"]["title"])).filter(|t| !t.is_empty()).unwrap_or_else(|| nome.into());
    let mut c = No::collection(titulo, itens).com_origem("openapi", txt(if v["openapi"].is_null() { &v["swagger"] } else { &v["openapi"] }));
    let g = c.grupo_mut().unwrap();
    g.aberto = true;
    g.auth = auth_geral;
    g.variaveis = vars;
    z.collections.push(c);
    z.avisos = a.prontos();
    Ok(z)
}

fn operacao<'a>(s: &Spec<'a>, rota: &str, comum: &'a Value, metodo: &str, o: &'a Value, vars: &mut Vec<Linha>, a: &mut Avisos) -> No {
    // O parâmetro da operação ganha do que vale para o caminho todo.
    let mut params: Vec<&Value> = Vec::new();
    for p in [comum, o].into_iter().flat_map(|x| x["parameters"].as_array().into_iter().flatten()).map(|p| s.ver(p)) {
        params.retain(|x| x["name"] != p["name"] || x["in"] != p["in"]);
        params.push(p);
    }
    let mut r = Request::novo(&metodo.to_uppercase(), "");
    let mut url = rota.to_owned();
    let mut cookies = Vec::new();
    let mut campos: Vec<Linha> = Vec::new();
    let mut docs = Vec::new();
    for p in &params {
        let nome = txt(&p["name"]);
        let (x, _) = s.do_conteudo(if p["content"].is_object() { p["content"].as_object().and_then(|m| m.values().next()).unwrap_or(p) } else { p });
        // No Swagger 2 o tipo mora no próprio parâmetro.
        let valor = plano(&if x.is_null() && p["schema"].is_null() { s.exemplo(p, &mut Vec::new()) } else { x });
        let obrigatorio = p["required"] == true;
        match p["in"].as_str().unwrap_or_default() {
            "path" => {
                let limpo: String = nome.chars().map(|c| if c.is_alphanumeric() || "_.-".contains(c) { c } else { '_' }).collect();
                url = url.replace(&format!("{{{nome}}}"), &format!("{{{{{limpo}}}}}"));
                por_variavel(vars, Linha::nova(limpo, valor));
            }
            "query" => r.params.push(Linha::nova(&nome, valor).desligada(!obrigatorio)),
            "header" if !["accept", "content-type", "authorization"].contains(&nome.to_lowercase().as_str()) => r.headers.push(Linha::nova(&nome, valor).desligada(!obrigatorio)),
            "cookie" => cookies.push(format!("{nome}={valor}")),
            "formData" => {
                let mut l = Linha::nova(&nome, valor).desligada(!obrigatorio);
                l.virar_arquivo(p["type"] == "file");
                campos.push(l);
            }
            _ => {}
        }
        let d = txt(&p["description"]);
        if !d.trim().is_empty() && p["in"] != "body" {
            docs.push(format!("- `{nome}`: {}", d.trim().replace('\n', " ")));
        }
    }
    // Parâmetro usado no caminho sem estar declarado.
    static SOLTO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|[^{])\{([^{}/]+)\}").unwrap());
    while let Some(c) = SOLTO.captures(&url) {
        let nome = c[2].to_owned();
        por_variavel(vars, Linha::nova(&nome, ""));
        let m = c.get(0).unwrap();
        url = format!("{}{}{{{{{nome}}}}}{}", &url[..m.start()], &c[1], &url[m.end()..]);
    }
    // A operação pode morar em outro servidor.
    let outro = [&o["servers"], &comum["servers"]].into_iter().map(|x| txt(&x[0]["url"])).find(|u| u.contains("://"));
    r.url = format!("{}{url}", outro.as_deref().map_or("{{baseUrl}}", |u| u.trim_end_matches('/')));
    if !cookies.is_empty() {
        r.headers.push(Linha::nova("Cookie", cookies.join("; ")));
    }
    let nome = ["summary", "operationId"].iter().map(|k| txt(&o[*k])).find(|t| !t.trim().is_empty()).unwrap_or_else(|| format!("{} {rota}", r.metodo));

    let b = s.ver(&o["requestBody"]);
    if let Some(m) = b["content"].as_object() {
        let achar = |t: &str| m.iter().find(|(k, _)| k.to_lowercase().contains(t));
        if let Some((tipo, c)) = achar("json").or_else(|| achar("urlencoded")).or_else(|| achar("multipart")).or_else(|| m.iter().next()) {
            r.corpo = corpo(s, tipo, c, &mut r.headers);
        }
    } else if let Some(p) = params.iter().find(|p| p["in"] == "body") {
        let tipo = s.v["consumes"][0].as_str().or(o["consumes"][0].as_str()).unwrap_or("application/json");
        r.corpo = corpo(s, tipo, p, &mut r.headers);
    } else if !campos.is_empty() {
        r.corpo = if campos.iter().any(Linha::e_arquivo) || o["consumes"][0].as_str().is_some_and(|c| c.contains("multipart")) { Corpo { modo: Modo::Partes, partes: campos, ..Default::default() } } else { Corpo::novo(Modo::Formulario, super::super::modelo::formulario_de(&campos)) };
    }

    let mut d: Vec<String> = Vec::new();
    if o["deprecated"] == true {
        d.push("**Obsoleta.** Quem mantém a API pede para não usar mais.".into());
    }
    let descricao = txt(&o["description"]);
    if !descricao.trim().is_empty() {
        d.push(descricao.trim().into());
    }
    if !docs.is_empty() {
        d.push(format!("**Parâmetros**\n\n{}", docs.join("\n")));
    }
    let mut respostas = Vec::new();
    for (codigo, x) in o["responses"].as_object().into_iter().flatten() {
        let x = s.ver(x);
        let t = txt(&x["description"]);
        if !t.trim().is_empty() {
            respostas.push(format!("- `{codigo}`: {}", t.trim().replace('\n', " ")));
        }
        // Só o exemplo escrito por alguém. Inventar resposta enganaria.
        for (tipo, c) in x["content"].as_object().into_iter().flatten().filter(|(k, _)| k.contains("json")).take(1) {
            if let (v, true) = s.do_conteudo(c) {
                let corpo = if v.is_string() { txt(&v) } else { arrumado(&v) };
                r.exemplos.push(exemplo(&format!("Exemplo {codigo}"), codigo.parse().unwrap_or(200), "", vec![("Content-Type".into(), tipo.clone())], corpo, (&r.metodo, &r.url)));
            }
        }
    }
    if !respostas.is_empty() {
        d.push(format!("**Respostas**\n\n{}", respostas.join("\n")));
    }
    r.docs = d.join("\n\n");
    if o["callbacks"].is_object() {
        a.por("Chamada de volta da API não vira request", &nome);
    }
    No::request(nome.trim(), r).com_origem("openapi", format!("{} {rota}", metodo.to_uppercase()))
}

fn corpo<'a>(s: &Spec<'a>, tipo: &str, c: &'a Value, headers: &mut Vec<Linha>) -> Corpo {
    let (x, _) = s.do_conteudo(c);
    let t = tipo.to_lowercase();
    if t.contains("json") {
        if t != "application/json" {
            headers.push(Linha::nova("Content-Type", tipo));
        }
        let texto = if let Value::String(t) = &x { if cara_de_json(t) { t.clone() } else { arrumado(&x) } } else { arrumado(&x) };
        return Corpo::novo(Modo::Json, if x.is_null() { "{}".into() } else { texto });
    }
    if t.contains("urlencoded") || t.contains("multipart") {
        let l: Vec<Linha> = s
            .propriedades(&c["schema"], 0)
            .into_iter()
            .filter(|(_, e)| e["readOnly"] != true)
            .map(|(k, e)| {
                let binario = |e: &Value| e["format"] == "binary" || !e["contentMediaType"].is_null();
                let arquivo = binario(e) || (e["type"] == "array" && binario(s.ver(&e["items"])));
                let v = if x[k].is_null() { s.exemplo(e, &mut Vec::new()) } else { x[k].clone() };
                let mut l = Linha::nova(k.as_str(), if arquivo { String::new() } else if v.is_object() { v.to_string() } else { plano(&v) });
                l.virar_arquivo(arquivo && t.contains("multipart"));
                l
            })
            .collect();
        return if t.contains("multipart") { Corpo { modo: Modo::Partes, partes: l, ..Default::default() } } else { Corpo::novo(Modo::Formulario, super::super::modelo::formulario_de(&l)) };
    }
    if c["schema"]["format"] == "binary" || t.contains("octet-stream") || t.starts_with("image/") {
        headers.push(Linha::nova("Content-Type", tipo));
        return Corpo { modo: Modo::Arquivo, ..Default::default() };
    }
    headers.push(Linha::nova("Content-Type", if tipo.contains('*') { "text/plain" } else { tipo }));
    Corpo::novo(Modo::Texto, if x.is_string() { txt(&x) } else { String::new() })
}

/// O esquema que descreve um valor de exemplo.
fn esquema(v: &Value) -> Value {
    match v {
        Value::Null => json!({"nullable": true}),
        Value::Bool(_) => json!({"type": "boolean"}),
        Value::Number(n) => json!({"type": if n.is_f64() { "number" } else { "integer" }}),
        Value::String(_) => json!({"type": "string"}),
        Value::Array(l) => json!({"type": "array", "items": l.first().map(esquema).unwrap_or_else(|| json!({}))}),
        Value::Object(m) => json!({"type": "object", "properties": m.iter().map(|(k, x)| (k.clone(), esquema(x))).collect::<Map<_, _>>()}),
    }
}

struct Saida<'a> {
    caminhos: Map<String, Value>,
    esquemas: Map<String, Value>,
    servidores: Vec<(String, String)>,
    /// Operações com endereço escrito direto, que podem ser de outro servidor.
    diretos: Vec<(String, String, String)>,
    ids: BTreeSet<String>,
    ambientes: &'a [Ambiente],
}

pub(super) fn exportar(c: &[No], ambientes: &[Ambiente], destino: &Path, a: &mut Avisos) -> std::io::Result<()> {
    let mut s = Saida { caminhos: Map::new(), esquemas: Map::new(), servidores: Vec::new(), diretos: Vec::new(), ids: BTreeSet::new(), ambientes };
    for x in c {
        s.andar(x.itens(), &mut vec![x], c.len() > 1, a);
    }
    // O endereço mais usado vale para todos, e o que foge dele fica na própria operação.
    if s.servidores.is_empty() {
        let mut conta: Vec<(usize, &str)> = Vec::new();
        for (_, _, u) in &s.diretos {
            match conta.iter_mut().find(|(_, x)| x == u) {
                Some((n, _)) => *n += 1,
                None => conta.push((1, u)),
            }
        }
        let maior = conta.iter().map(|(n, _)| *n).max().unwrap_or(0);
        s.servidores = conta.iter().find(|(n, _)| *n == maior).map(|(_, u)| (u.to_string(), String::new())).into_iter().collect();
    }
    for (c, m, u) in &s.diretos {
        if !s.servidores.iter().any(|(x, _)| x == u) {
            s.caminhos[c][m]["servers"] = json!([{"url": u}]);
        }
    }
    let mut m = json!({
        "openapi": "3.0.3",
        "info": {"title": if c.len() == 1 { c[0].nome.as_str() } else { "Conduit" }, "version": "1.0.0", "description": "Feito pelo Conduit a partir das collections. É uma aproximação: os esquemas saíram dos exemplos."},
        "servers": s.servidores.iter().map(|(u, d)| if d.is_empty() { json!({"url": u}) } else { json!({"url": u, "description": d}) }).collect::<Vec<_>>(),
        "paths": s.caminhos,
    });
    if s.servidores.is_empty() {
        m["servers"] = json!([{"url": "/"}]);
    }
    if !s.esquemas.is_empty() {
        m["components"] = json!({"securitySchemes": s.esquemas});
    }
    let yaml = destino.extension().is_some_and(|e| ["yaml", "yml"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    let texto = if yaml { super::super::yaml::escrever(m.as_object().unwrap()) } else { arrumado(&m) };
    gravar(&com_extensao(destino, "json"), &texto)
}

impl Saida<'_> {
    fn andar<'n>(&mut self, v: &'n [No], pais: &mut Vec<&'n No>, com_collection: bool, a: &mut Avisos) {
        for n in v {
            match n.como_request() {
                Some(r) => self.request(n, r, pais, com_collection, a),
                None => {
                    pais.push(n);
                    self.andar(n.itens(), pais, com_collection, a);
                    pais.pop();
                }
            }
        }
    }

    /// Os valores que uma variável tem, na collection e em cada ambiente.
    fn valores(&self, nome: &str, pais: &[&No]) -> Vec<(String, String)> {
        let achar = |l: &[Linha]| l.iter().find(|l| l.ligada && !l.secreta && l.chave == nome && !l.valor.is_empty()).map(|l| l.valor.clone());
        let mut v: Vec<(String, String)> = self.ambientes.iter().filter_map(|e| Some((achar(&e.valores)?, e.nome.clone()))).collect();
        if v.is_empty() {
            v.extend(pais.iter().rev().filter_map(|p| achar(&p.como_grupo()?.variaveis)).next().map(|x| (x, String::new())));
        }
        v
    }

    fn request(&mut self, n: &No, r: &Request, pais: &[&No], com_collection: bool, a: &mut Avisos) {
        static VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{\s*([\w.$-]+)\s*\}\}").unwrap());
        let url = r.url.split('#').next().unwrap_or_default();
        // O começo do endereço vira servidor, e o que sobra vira caminho.
        let (base, caminho) = match url.split_once("://") {
            Some((e, resto)) => {
                let i = resto.find('/').unwrap_or(resto.len());
                (format!("{e}://{}", &resto[..i]), resto[i..].to_owned())
            }
            None => {
                let i = url.find('/').unwrap_or(url.len());
                (url[..i].to_owned(), url[i..].to_owned())
            }
        };
        if let Some(c) = VAR.captures(&base).filter(|c| c[0] == base) {
            for x in self.valores(&c[1], pais) {
                if x.0.contains("://") && !x.0.contains("{{") && !self.servidores.iter().any(|(u, _)| *u == x.0) {
                    self.servidores.push(x);
                }
            }
        }
        let caminho = VAR.replace_all(if caminho.is_empty() { "/" } else { &caminho }, "{$1}").into_owned();
        let texto = |v: &str| if v.contains("{{") { json!({"schema": {"type": "string"}}) } else { json!({"schema": {"type": "string"}, "example": v}) };
        let mut params: Vec<Value> = Vec::new();
        for c in VAR.captures_iter(&r.url[r.url.find("://").map_or(0, |i| i + 3)..]).filter(|c| caminho.contains(&format!("{{{}}}", &c[1]))) {
            let mut p = json!({"name": &c[1], "in": "path", "required": true, "schema": {"type": "string"}});
            if let Some((v, _)) = self.valores(&c[1], pais).first() {
                p["example"] = v.clone().into();
            }
            if !params.iter().any(|x| x["name"] == p["name"]) {
                params.push(p);
            }
        }
        for (onde, l) in r.params.iter().map(|l| ("query", l)).chain(r.headers.iter().map(|l| ("header", l))).filter(|(_, l)| !l.vazia()) {
            if onde == "header" && ["accept", "content-type", "authorization", "cookie"].contains(&l.chave.to_lowercase().as_str()) || params.iter().any(|x| x["name"] == l.chave && x["in"] == onde) {
                continue;
            }
            let mut p = json!({"name": l.chave, "in": onde, "required": false});
            p.as_object_mut().unwrap().extend(texto(&l.valor).as_object().unwrap().clone());
            params.push(p);
        }
        let base_id: String = super::super::disco::slug(&n.nome).split('-').enumerate().map(|(i, p)| if i == 0 { p.to_owned() } else { p[..1].to_uppercase() + &p[1..] }).collect();
        let base_id = if base_id.is_empty() { "operacao".into() } else { base_id };
        let id = (1..).map(|i| if i == 1 { base_id.clone() } else { format!("{base_id}{i}") }).find(|i| !self.ids.contains(i)).unwrap();
        self.ids.insert(id.clone());
        let mut o = json!({"operationId": id, "summary": n.nome});
        if !r.docs.is_empty() {
            o["description"] = r.docs.clone().into();
        }
        let tag = if pais.len() > 1 { Some(&pais[pais.len() - 1].nome) } else if com_collection { Some(&pais[0].nome) } else { None };
        if let Some(t) = tag {
            o["tags"] = json!([t]);
        }
        if !params.is_empty() {
            o["parameters"] = params.into();
        }
        if let Some(b) = corpo_para(r) {
            o["requestBody"] = json!({"content": b});
        }
        let mut respostas = Map::new();
        for e in &r.exemplos {
            let t = txt(&e["response"]["body"]);
            let mut x = json!({"description": Some(txt(&e["name"])).filter(|t| !t.is_empty()).unwrap_or_else(|| "Resposta".into())});
            if let Ok(v) = serde_json::from_str::<Value>(&t) {
                x["content"] = json!({"application/json": {"schema": esquema(&v), "example": v}});
            }
            respostas.entry(txt(&e["status"])).or_insert(x);
        }
        if respostas.is_empty() {
            respostas.insert("200".into(), json!({"description": "Resposta de sucesso"}));
        }
        o["responses"] = respostas.into();
        let (x, _) = super::super::auth::efetiva(r, pais);
        if let Some((nome, e)) = x.and_then(seguranca) {
            self.esquemas.insert(nome.clone(), e);
            o["security"] = json!([{nome: []}]);
        }
        let metodo = r.metodo.to_lowercase();
        if !METODOS.contains(&metodo.as_str()) {
            a.por("O OpenAPI não aceita este método", &n.nome);
            return;
        }
        let c = self.caminhos.entry(caminho.clone()).or_insert_with(|| json!({}));
        if c[&metodo].is_object() {
            a.por("Já havia uma operação com o mesmo caminho e método", &n.nome);
            return;
        }
        c[&metodo] = o;
        if base.contains("://") && !base.contains("{{") {
            self.diretos.push((caminho, metodo, base));
        }
    }
}

fn corpo_para(r: &Request) -> Option<Value> {
    let c = &r.corpo;
    let tipo = r.headers.iter().find(|h| h.ligada && h.chave.eq_ignore_ascii_case("content-type")).map(|h| h.valor.clone());
    let campos = |l: &[Linha]| -> Value {
        let p: Map<String, Value> = l.iter().filter(|l| !l.vazia()).map(|l| (l.chave.clone(), if l.e_arquivo() { json!({"type": "string", "format": "binary"}) } else { json!({"type": "string", "example": l.valor}) })).collect();
        json!({"schema": {"type": "object", "properties": p}})
    };
    Some(match c.modo {
        Modo::Nenhum => return None,
        Modo::Json => match serde_json::from_str::<Value>(&c.texto) {
            Ok(v) => json!({tipo.unwrap_or_else(|| "application/json".into()): {"schema": esquema(&v), "example": v}}),
            Err(_) => json!({"application/json": {"example": c.texto}}),
        },
        Modo::Texto => json!({tipo.unwrap_or_else(|| "text/plain".into()): {"schema": {"type": "string"}, "example": c.texto}}),
        Modo::Formulario => json!({"application/x-www-form-urlencoded": campos(&super::super::envio::campos_do_formulario(&c.texto))}),
        Modo::Partes => json!({"multipart/form-data": campos(&c.partes)}),
        Modo::GraphQl => {
            let mut v = json!({"query": c.texto});
            let x = variaveis_do_graphql(c);
            if !x.is_null() {
                v["variables"] = x;
            }
            json!({"application/json": {"schema": esquema(&v), "example": v}})
        }
        Modo::Arquivo => json!({tipo.unwrap_or_else(|| "application/octet-stream".into()): {"schema": {"type": "string", "format": "binary"}}}),
    })
}

fn seguranca(x: &Auth) -> Option<(String, Value)> {
    Some(match x.tipo() {
        TipoDeAuth::Herdar | TipoDeAuth::Nenhuma => return None,
        TipoDeAuth::Bearer => ("bearer".into(), json!({"type": "http", "scheme": "bearer"})),
        TipoDeAuth::Basic => ("basic".into(), json!({"type": "http", "scheme": "basic"})),
        TipoDeAuth::Chave => {
            let nome = x.campo("key");
            let limpo: String = nome.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
            (format!("chave-{limpo}"), json!({"type": "apiKey", "name": nome, "in": if x.campo("in").is_empty() { "header".to_owned() } else { x.campo("in") }}))
        }
        TipoDeAuth::OAuth2 => {
            let escopos: Map<String, Value> = x.campo("scope").split_whitespace().filter(|s| !s.contains("{{")).map(|s| (s.to_owned(), "".into())).collect();
            ("oauth2".into(), json!({"type": "oauth2", "flows": {(if x.campo("grant") == "password" { "password" } else { "clientCredentials" }): {"tokenUrl": x.campo("tokenUrl"), "scopes": escopos}}}))
        }
    })
}
