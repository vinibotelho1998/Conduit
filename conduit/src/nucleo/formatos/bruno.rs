//! Bruno: uma pasta com `bruno.json` e um arquivo `.bru` por request. O `.bru` é feito de blocos, e
//! cada bloco fecha com uma chave no começo da linha.
use super::*;

const METODOS: [&str; 9] = ["get", "post", "put", "patch", "delete", "head", "options", "trace", "connect"];

struct Bru {
    blocos: Vec<(String, String)>,
    listas: Vec<(String, Vec<String>)>,
}

impl Bru {
    fn ler(t: &str) -> Self {
        let t = t.replace("\r\n", "\n");
        let l: Vec<&str> = t.trim_start_matches('\u{feff}').split('\n').collect();
        let mut b = Self { blocos: Vec::new(), listas: Vec::new() };
        let mut i = 0;
        while i < l.len() {
            let cabeca = l[i].trim_end();
            i += 1;
            if let Some(n) = cabeca.strip_suffix('[') {
                let mut v = Vec::new();
                while i < l.len() && !l[i].starts_with(']') {
                    v.extend(l[i].split(',').map(|x| x.trim().trim_start_matches('~').to_owned()).filter(|x| !x.is_empty()));
                    i += 1;
                }
                i += 1;
                b.listas.push((n.trim().into(), v));
                continue;
            }
            let Some(n) = cabeca.strip_suffix('{').map(str::trim).filter(|n| !n.is_empty() && !cabeca.starts_with([' ', '\t'])) else {
                // `vars:secret [a, b]` e `headers {}` numa linha só.
                if let Some((n, r)) = cabeca.split_once('[').filter(|(_, r)| r.ends_with(']')) {
                    b.listas.push((n.trim().into(), r.trim_end_matches(']').split(',').map(|x| x.trim().trim_start_matches('~').to_owned()).filter(|x| !x.is_empty()).collect()));
                }
                continue;
            };
            // O Conduit 1 gravava o corpo sem recuo, com chaves no começo da linha. Aí só contando.
            let solto = l[i..].iter().find(|x| !x.trim().is_empty()).is_some_and(|x| !x.starts_with([' ', '\t', '}']));
            let de = i;
            if solto {
                let mut fundo = 1i32;
                while i < l.len() {
                    fundo += l[i].matches('{').count() as i32 - l[i].matches('}').count() as i32;
                    if fundo <= 0 {
                        break;
                    }
                    i += 1;
                }
            } else {
                while i < l.len() && !l[i].starts_with('}') {
                    i += 1;
                }
            }
            let miolo: Vec<&str> = l[de..i.min(l.len())].iter().map(|x| if solto { x } else { x.strip_prefix("  ").unwrap_or(x) }).collect();
            i += 1;
            b.blocos.push((n.into(), miolo.join("\n")));
        }
        b
    }

    fn texto(&self, nome: &str) -> Option<&str> {
        self.blocos.iter().find(|(n, _)| n == nome).map(|(_, t)| t.as_str())
    }

    /// As linhas `chave: valor`. Um `~` na frente quer dizer desligada, e `'''` abre várias linhas.
    fn pares(&self, nome: &str) -> Vec<Linha> {
        let mut v = Vec::new();
        let mut l = self.texto(nome).unwrap_or_default().split('\n');
        while let Some(x) = l.next() {
            let x = x.trim();
            let (ligada, x) = x.strip_prefix('~').map_or((true, x), |r| (false, r));
            // A chave pode vir entre aspas quando tem dois pontos.
            let (k, valor) = match x.strip_prefix('"').and_then(|r| r.split_once("\":")) {
                Some((k, r)) => (k.to_owned(), r.trim()),
                None => match x.split_once(':') {
                    Some((k, r)) => (k.trim().to_owned(), r.trim()),
                    None => continue,
                },
            };
            let mut valor = valor.to_owned();
            if let Some(r) = valor.strip_prefix("'''") {
                let mut t: Vec<String> = Some(r.to_owned()).filter(|r| !r.is_empty()).into_iter().collect();
                for x in l.by_ref() {
                    if x.trim_end().ends_with("'''") {
                        let fim = x.trim_end().trim_end_matches("'''");
                        if !fim.trim().is_empty() {
                            t.push(fim.strip_prefix("  ").unwrap_or(fim).into());
                        }
                        break;
                    }
                    t.push(x.strip_prefix("  ").unwrap_or(x).into());
                }
                valor = t.join("\n");
            }
            if !k.is_empty() {
                v.push(Linha::nova(k, valor).desligada(!ligada));
            }
        }
        v
    }

    fn campo(&self, bloco: &str, nome: &str) -> String {
        self.pares(bloco).into_iter().find(|l| l.chave == nome).map(|l| l.valor).unwrap_or_default()
    }

    fn auth(&self, modo: &str, nome: &str, a: &mut Avisos) -> Auth {
        let c = |n: &str| self.campo(&format!("auth:{modo}"), n);
        match modo {
            "" | "inherit" => Auth::default(),
            "none" => Auth::nova(TipoDeAuth::Nenhuma, &[]),
            "bearer" => Auth::nova(TipoDeAuth::Bearer, &[("token", &c("token"))]),
            "basic" => Auth::nova(TipoDeAuth::Basic, &[("username", &c("username")), ("password", &c("password"))]),
            "apikey" => Auth::nova(TipoDeAuth::Chave, &[("key", &c("key")), ("value", &c("value")), ("in", if c("placement").contains("query") { "query" } else { "header" })]),
            "oauth2" => {
                let mut x = Auth::nova(TipoDeAuth::OAuth2, &[("tokenUrl", &c("access_token_url")), ("clientId", &c("client_id")), ("clientSecret", &c("client_secret")), ("scope", &c("scope"))]);
                match c("grant_type").as_str() {
                    "password" => {
                        x.por("grant", "password");
                        x.por("username", &c("username"));
                        x.por("password", &c("password"));
                    }
                    "" | "client_credentials" => {}
                    _ => a.por("OAuth2 que abre o navegador virou client credentials", nome),
                }
                if c("credentials_placement").contains("header") {
                    x.por("clientAuth", "header");
                }
                let p = c("token_header_prefix");
                if !p.is_empty() && p != "Bearer" {
                    x.por("prefix", &p);
                }
                x
            }
            t => {
                a.por(&format!("Autenticação {t} não tem igual aqui"), nome);
                Auth::default()
            }
        }
    }

    fn tem_script(&self) -> bool {
        self.blocos.iter().any(|(n, t)| (n.starts_with("script:") || n == "tests") && !t.trim().is_empty())
    }
}

/// `res.body.a.b` do Bruno no jeito das regras daqui.
fn onde(t: &str) -> Option<String> {
    let t = t.trim();
    Some(match t {
        "res.status" => "status".into(),
        "res.responseTime" => "tempo".into(),
        "res.body" => "corpo".into(),
        _ => match t.strip_prefix("res.headers") {
            Some(h) => format!("header.{}", h.trim_start_matches(['.', '[', '\'', '"']).trim_end_matches([']', '\'', '"'])),
            None => onde_do_json(&t.strip_prefix("res.body").filter(|r| r.starts_with(['.', '[']))?.replace('\'', "\"")),
        },
    })
}

fn onde_para(t: &str) -> Option<String> {
    let b = t.to_lowercase();
    Some(match b.as_str() {
        "status" => "res.status".into(),
        "tempo" => "res.responseTime".into(),
        "corpo" => "res.body".into(),
        "tamanho" => return None,
        _ if b.starts_with("header.") => format!("res.headers['{}']", &b[7..]),
        _ if b.starts_with("cookie.") || t.starts_with("..") || t.contains('*') => return None,
        _ => {
            let j = json_do_onde(t);
            format!("res.body{}{j}", if j.starts_with('[') { "" } else { "." })
        }
    })
}

fn request(t: &str, reserva: &str, vars: &mut Vec<Linha>, a: &mut Avisos) -> Option<(No, i64)> {
    let b = Bru::ler(t);
    let nome = Some(b.campo("meta", "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| reserva.into());
    let tipo = b.campo("meta", "type");
    if !["", "http", "graphql", "http-request", "graphql-request"].contains(&tipo.as_str()) {
        a.por("Só trago HTTP, este é de outro tipo", &nome);
        return None;
    }
    let metodo = METODOS.into_iter().find(|m| b.texto(m).is_some()).or_else(|| b.texto("http").map(|_| "http"))?;
    let c = |n: &str| b.campo(metodo, n);
    let mut r = Request::novo(&if metodo == "http" { c("method") } else { metodo.into() }.to_uppercase(), &c("url"));
    // A query vem na url e também no bloco, que é o único que sabe dos desligados.
    let mut params = b.pares("params:query");
    params.extend(b.pares("query"));
    if params.is_empty() {
        r.separar_query();
    } else {
        r.url = super::super::modelo::partir_url(&r.url).0;
        for p in &mut params {
            if p.valor.contains('%') {
                p.valor = super::super::modelo::decodificar(&p.valor.replace('+', "%2B"));
            }
        }
        r.params = params;
    }
    let valores: Vec<(String, String)> = b.pares("params:path").into_iter().map(|l| (l.chave, l.valor)).collect();
    r.url = variaveis_do_caminho(&r.url, &valores, vars);
    r.headers = b.pares("headers");
    let texto = |n: &str| b.texto(n).unwrap_or_default().trim_matches('\n').to_owned();
    let modo = c("body");
    // O modo diz qual vale: o Bruno guarda também os corpos que não estão em uso.
    let modo = if modo.is_empty() { ["json", "text", "xml", "sparql", "form-urlencoded", "multipart-form", "graphql", "file"].into_iter().find(|m| b.texto(&format!("body:{m}")).is_some()).unwrap_or_default().to_owned() } else { modo };
    r.corpo = match modo.as_str() {
        "json" => Corpo::novo(Modo::Json, texto("body:json")),
        "text" | "xml" | "sparql" => {
            let t = texto(&format!("body:{modo}"));
            if modo != "text" && !r.headers.iter().any(|h| h.chave.eq_ignore_ascii_case("content-type")) {
                r.headers.push(Linha::nova("Content-Type", if modo == "xml" { "application/xml" } else { "application/sparql-query" }));
            }
            Corpo::novo(Modo::Texto, t)
        }
        "form-urlencoded" | "formUrlEncoded" => Corpo::novo(Modo::Formulario, super::super::modelo::formulario_de(&b.pares("body:form-urlencoded"))),
        "multipart-form" | "multipartForm" => Corpo {
            modo: Modo::Partes,
            partes: b
                .pares("body:multipart-form")
                .into_iter()
                .flat_map(|l| {
                    let valor = l.valor.split(" @contentType(").next().unwrap_or_default().trim().to_owned();
                    let arquivos: Option<Vec<String>> = valor.strip_prefix("@file(").map(|r| r.trim_end_matches(')').split('|').map(str::to_owned).collect());
                    let de_arquivo = arquivos.is_some();
                    arquivos.unwrap_or_else(|| vec![valor]).into_iter().map(move |v| {
                        let mut x = Linha { valor: v, ..l.clone() };
                        x.virar_arquivo(de_arquivo);
                        x
                    })
                })
                .collect(),
            ..Default::default()
        },
        "graphql" => graphql(&texto("body:graphql").into(), &texto("body:graphql:vars").into()),
        "file" => {
            let f = b.pares("body:file").into_iter().find(|l| l.ligada).map(|l| l.valor).unwrap_or_default();
            Corpo { modo: Modo::Arquivo, arquivo: f.strip_prefix("@file(").and_then(|r| r.split_once(')')).map(|(f, _)| f.to_owned()).unwrap_or(f), ..Default::default() }
        }
        _ => Corpo::default(),
    };
    let mut auth = c("auth");
    if auth.is_empty() {
        auth = b.blocos.iter().find_map(|(n, _)| n.strip_prefix("auth:")).unwrap_or_default().into();
    }
    // O Conduit 1 escrevia none tanto para sem autenticação como para herdada.
    r.auth = b.auth(&auth, &nome, a);
    r.docs = b.texto("docs").unwrap_or_default().trim().into();
    if b.campo("settings", "followRedirects") == "false" {
        r.ajustes.seguir = false;
    }
    for l in b.pares("vars:post-response").into_iter().filter(|l| l.ligada) {
        match onde(&l.valor) {
            Some(o) => r.regras.push(Regra { onde: o, conta: Conta::Guardar, alvo: l.chave }),
            None => a.por("Variável calculada depois da resposta não veio", &nome),
        }
    }
    for l in b.pares("assert").into_iter().filter(|l| l.ligada) {
        let (op, alvo) = l.valor.split_once(' ').map_or((l.valor.as_str(), ""), |(a, b)| (a, b.trim()));
        let conta = match op {
            "eq" => Conta::Igual,
            "neq" => Conta::Diferente,
            "gt" => Conta::Maior,
            "lt" => Conta::Menor,
            "contains" => Conta::Contem,
            "isDefined" => Conta::Existe,
            _ => {
                a.por("Conferência sem igual aqui não veio", &nome);
                continue;
            }
        };
        match onde(&l.chave) {
            Some(o) => r.regras.push(Regra { onde: o, conta, alvo: alvo.trim_matches(['"', '\'']).into() }),
            None => a.por("Conferência sem igual aqui não veio", &nome),
        }
    }
    if !b.pares("vars:pre-request").is_empty() {
        a.por("Variável que só valia num request foi para a collection", &nome);
        for l in b.pares("vars:pre-request") {
            if !vars.iter().any(|v| v.chave == l.chave) {
                vars.push(l);
            }
        }
    }
    if b.tem_script() {
        a.por("Script não veio, só o que cabia em regra", &nome);
    }
    let seq = b.campo("meta", "seq").parse().unwrap_or(9999);
    Some((No::request(nome, r).com_origem("bruno", reserva), seq))
}

fn pasta(p: &Path, raiz: bool, vars: &mut Vec<Linha>, a: &mut Avisos, fundo: usize) -> std::io::Result<Vec<No>> {
    let mut v: Vec<(No, i64)> = Vec::new();
    let mut nomes: Vec<PathBuf> = fs::read_dir(p)?.flatten().map(|e| e.path()).collect();
    nomes.sort();
    for f in nomes {
        let nome = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if f.is_dir() {
            if nome.starts_with('.') || nome == "node_modules" || (raiz && nome == "environments") || fundo > 30 {
                continue;
            }
            let mut n = No::pasta(&nome, pasta(&f, false, vars, a, fundo + 1)?);
            let mut seq = 9999;
            if let Ok(t) = fs::read_to_string(f.join("folder.bru")) {
                let b = Bru::ler(&t);
                n.nome = Some(b.campo("meta", "name")).filter(|n| !n.is_empty()).unwrap_or(nome);
                seq = b.campo("meta", "seq").parse().unwrap_or(9999);
                do_grupo(&b, &mut n, a);
            } else if n.itens().is_empty() {
                continue;
            }
            v.push((n, seq));
        } else if nome.ends_with(".bru") && nome != "folder.bru" && nome != "collection.bru" {
            let t = String::from_utf8_lossy(&fs::read(&f)?).into_owned();
            v.extend(request(&t, nome.trim_end_matches(".bru"), vars, a));
        }
    }
    v.sort_by_key(|(_, s)| *s);
    Ok(v.into_iter().map(|(n, _)| n).collect())
}

/// O que vale para tudo que está dentro de uma pasta ou da collection.
fn do_grupo(b: &Bru, n: &mut No, a: &mut Avisos) {
    let nome = n.nome.clone();
    let h = b.pares("headers");
    if !h.is_empty() {
        a.por("Os headers da pasta foram copiados para cada request", &nome);
        espalhar_headers(n, &h);
    }
    if b.tem_script() {
        a.por("Script que valia para a pasta não veio", &nome);
    }
    let g = n.grupo_mut().unwrap();
    g.variaveis.splice(0..0, b.pares("vars:pre-request"));
    g.auth = b.auth(&b.campo("auth", "mode"), &nome, a);
}

pub(super) fn importar_arquivo(p: &Path) -> Result<Trazido, String> {
    let mut z = Trazido::novo(Formato::Bruno);
    let mut a = Avisos::default();
    let nome = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut vars = Vec::new();
    let (n, _) = request(&ler_texto(p)?, &nome, &mut vars, &mut a).ok_or("Este arquivo .bru não tem um request.")?;
    let mut c = No::collection(nome, vec![n]);
    let g = c.grupo_mut().unwrap();
    g.aberto = true;
    g.variaveis = vars;
    z.collections.push(c);
    z.avisos = a.prontos();
    Ok(z)
}

pub(super) fn importar_pasta(p: &Path) -> Result<Trazido, String> {
    let mut z = Trazido::novo(Formato::Bruno);
    let mut a = Avisos::default();
    let mut vars = Vec::new();
    let itens = pasta(p, true, &mut vars, &mut a, 0).map_err(|e| format!("Não consegui ler a pasta: {e}"))?;
    let config: Value = fs::read_to_string(p.join("bruno.json")).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).unwrap_or_default();
    if itens.is_empty() && config.is_null() {
        return Err("A pasta não tem nenhum arquivo do Bruno.".into());
    }
    let nome = Some(txt(&config["name"])).filter(|n| !n.is_empty()).unwrap_or_else(|| p.file_name().unwrap_or_default().to_string_lossy().into_owned());
    let mut c = No::collection(nome, itens);
    c.grupo_mut().unwrap().aberto = true;
    c.grupo_mut().unwrap().variaveis = vars;
    if let Ok(t) = fs::read_to_string(p.join("collection.bru")) {
        do_grupo(&Bru::ler(&t), &mut c, &mut a);
    }
    z.collections.push(c);
    let mut envs: Vec<PathBuf> = fs::read_dir(p.join("environments")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "bru")).collect();
    envs.sort();
    for f in envs {
        let b = Bru::ler(&ler_texto(&f)?);
        let mut v = b.pares("vars");
        for n in b.listas.iter().filter(|(n, _)| n == "vars:secret").flat_map(|(_, l)| l) {
            v.push(Linha::segredo(n.as_str(), ""));
        }
        z.ambientes.push(Ambiente::novo(f.file_stem().unwrap_or_default().to_string_lossy(), v));
    }
    z.avisos = a.prontos();
    Ok(z)
}

fn chave_bru(k: &str) -> String {
    if k.contains([':', '"', '{', '}', ' ']) { format!("\"{}\"", k.replace('"', "")) } else { k.into() }
}

fn valor_bru(v: &str) -> String {
    if v.contains('\n') { format!("'''\n{}\n  '''", recuado(v, "    ")) } else { v.into() }
}

fn recuado(t: &str, com: &str) -> String {
    t.split('\n').map(|l| if l.is_empty() { String::new() } else { format!("{com}{l}") }).collect::<Vec<_>>().join("\n")
}

fn bloco(s: &mut String, nome: &str, l: &[Linha]) {
    let l: Vec<String> = l.iter().filter(|l| !l.vazia()).map(|l| format!("  {}{}: {}", if l.ligada { "" } else { "~" }, chave_bru(&l.chave), valor_bru(&l.valor))).collect();
    if !l.is_empty() {
        *s += &format!("{nome} {{\n{}\n}}\n\n", l.join("\n"));
    }
}

fn texto_bru(s: &mut String, nome: &str, t: &str) {
    if !t.trim().is_empty() {
        *s += &format!("{nome} {{\n{}\n}}\n\n", recuado(t.trim_end_matches('\n'), "  "));
    }
}

fn modo_da_auth(x: &Auth) -> &'static str {
    match x.tipo() {
        TipoDeAuth::Herdar => "inherit",
        TipoDeAuth::Nenhuma => "none",
        TipoDeAuth::Bearer => "bearer",
        TipoDeAuth::Basic => "basic",
        TipoDeAuth::Chave => "apikey",
        TipoDeAuth::OAuth2 => "oauth2",
    }
}

fn auth_bru(s: &mut String, x: &Auth) {
    let l = |k: &str, v: String| Linha::nova(k, v);
    let c = |n: &str| x.campo(n);
    let v = match x.tipo() {
        TipoDeAuth::Herdar | TipoDeAuth::Nenhuma => return,
        TipoDeAuth::Bearer => vec![l("token", c("token"))],
        TipoDeAuth::Basic => vec![l("username", c("username")), l("password", c("password"))],
        TipoDeAuth::Chave => vec![l("key", c("key")), l("value", c("value")), l("placement", if c("in") == "query" { "queryparams" } else { "header" }.into())],
        TipoDeAuth::OAuth2 => {
            let senha = c("grant") == "password";
            let mut v = vec![l("grant_type", if senha { "password" } else { "client_credentials" }.into()), l("access_token_url", c("tokenUrl"))];
            if senha {
                v.extend([l("username", c("username")), l("password", c("password"))]);
            }
            v.extend([l("client_id", c("clientId")), l("client_secret", c("clientSecret")), l("scope", c("scope")), l("credentials_placement", if c("clientAuth") == "header" { "basic_auth_header" } else { "body" }.into())]);
            v
        }
    };
    bloco(s, &format!("auth:{}", modo_da_auth(x)), &v);
}

fn request_bru(n: &No, r: &Request, seq: usize, a: &mut Avisos) -> String {
    let c = &r.corpo;
    let modo = match c.modo {
        Modo::Nenhum => "none",
        Modo::Json => "json",
        Modo::Texto => "text",
        Modo::Formulario => "form-urlencoded",
        Modo::Partes => "multipart-form",
        Modo::GraphQl => "graphql",
        Modo::Arquivo => "file",
    };
    let mut s = format!("meta {{\n  name: {}\n  type: {}\n  seq: {seq}\n}}\n\n", n.nome, if c.modo == Modo::GraphQl { "graphql" } else { "http" });
    let metodo = r.metodo.to_lowercase();
    let url = r.url_inteira();
    if METODOS.contains(&metodo.as_str()) {
        s += &format!("{metodo} {{\n");
    } else {
        s += &format!("http {{\n  method: {}\n", r.metodo);
    }
    s += &format!("  url: {url}\n  body: {modo}\n  auth: {}\n}}\n\n", modo_da_auth(&r.auth));
    bloco(&mut s, "params:query", &r.params);
    bloco(&mut s, "headers", &r.headers);
    auth_bru(&mut s, &r.auth);
    match c.modo {
        Modo::Nenhum => {}
        Modo::Json => texto_bru(&mut s, "body:json", &c.texto),
        Modo::Texto => texto_bru(&mut s, "body:text", &c.texto),
        Modo::Formulario => bloco(&mut s, "body:form-urlencoded", &super::super::envio::campos_do_formulario(&c.texto)),
        Modo::Partes => {
            let l: Vec<Linha> = c.partes.iter().map(|l| if l.e_arquivo() { Linha { valor: format!("@file({})", l.valor), ..l.clone() } } else { l.clone() }).collect();
            bloco(&mut s, "body:multipart-form", &l);
        }
        Modo::GraphQl => {
            texto_bru(&mut s, "body:graphql", &c.texto);
            texto_bru(&mut s, "body:graphql:vars", &c.variaveis);
        }
        Modo::Arquivo => bloco(&mut s, "body:file", &[Linha::nova("file", format!("@file({})", c.arquivo))]),
    }
    let (mut guardar, mut conferir) = (Vec::new(), Vec::new());
    for x in r.regras.iter().filter(|x| !x.onde.trim().is_empty()) {
        let Some(o) = onde_para(x.onde.trim()) else {
            a.por("Regra sem igual no Bruno ficou de fora", &n.nome);
            continue;
        };
        match x.conta {
            Conta::Guardar => guardar.push(Linha::nova(&x.alvo, o)),
            c => {
                let op = match c {
                    Conta::Igual => "eq",
                    Conta::Diferente => "neq",
                    Conta::Contem => "contains",
                    Conta::Maior => "gt",
                    Conta::Menor => "lt",
                    _ => "isDefined",
                };
                conferir.push(format!("  {o}: {op}{}{}", if x.alvo.is_empty() { "" } else { " " }, x.alvo));
            }
        }
    }
    bloco(&mut s, "vars:post-response", &guardar);
    if !conferir.is_empty() {
        s += &format!("assert {{\n{}\n}}\n\n", conferir.join("\n"));
    }
    if !r.ajustes.seguir {
        s += "settings {\n  followRedirects: false\n}\n\n";
    }
    texto_bru(&mut s, "docs", &r.docs);
    s.trim_end().to_owned() + "\n"
}

fn grupo_bru(n: &No, seq: Option<usize>) -> String {
    let g = n.como_grupo().unwrap();
    let mut s = format!("meta {{\n  name: {}\n{}}}\n\n", n.nome, seq.map(|q| format!("  seq: {q}\n")).unwrap_or_default());
    s += &format!("auth {{\n  mode: {}\n}}\n\n", if seq.is_none() && g.auth.vazia() { "none" } else { modo_da_auth(&g.auth) });
    auth_bru(&mut s, &g.auth);
    bloco(&mut s, "vars:pre-request", &g.variaveis);
    s.trim_end().to_owned() + "\n"
}

fn escrever(v: &[No], p: &Path, a: &mut Avisos) -> std::io::Result<()> {
    let mut usados: BTreeSet<String> = ["folder", "collection", "environments"].map(str::to_owned).into();
    for (i, n) in v.iter().enumerate() {
        let nome = arquivo_livre(&n.nome, &mut usados);
        match n.como_request() {
            Some(r) => gravar(&p.join(format!("{nome}.bru")), &request_bru(n, r, i + 1, a))?,
            None => {
                gravar(&p.join(&nome).join("folder.bru"), &grupo_bru(n, Some(i + 1)))?;
                escrever(n.itens(), &p.join(&nome), a)?;
            }
        }
    }
    Ok(())
}

pub(super) fn exportar(c: &[No], ambientes: &[Ambiente], destino: &Path, a: &mut Avisos) -> std::io::Result<()> {
    let mut usados = BTreeSet::new();
    for x in c {
        // Cada collection do Bruno é uma pasta própria.
        let p = if c.len() == 1 { destino.to_owned() } else { destino.join(arquivo_livre(&x.nome, &mut usados)) };
        gravar(&p.join("bruno.json"), &arrumado(&json!({"version": "1", "name": x.nome, "type": "collection", "ignore": ["node_modules", ".git"]})))?;
        let g = x.como_grupo().unwrap();
        if !g.auth.vazia() || g.variaveis.iter().any(|l| !l.vazia()) {
            gravar(&p.join("collection.bru"), &grupo_bru(x, None))?;
        }
        escrever(x.itens(), &p, a)?;
        let mut nomes = BTreeSet::new();
        for e in ambientes {
            let (segredos, abertas): (Vec<Linha>, Vec<Linha>) = e.valores.iter().filter(|l| !l.vazia()).cloned().partition(|l| l.secreta);
            let mut s = String::new();
            bloco(&mut s, "vars", &abertas);
            if !segredos.is_empty() {
                s += &format!("vars:secret [\n{}\n]\n", segredos.iter().map(|l| format!("  {}{}", if l.ligada { "" } else { "~" }, l.chave)).collect::<Vec<_>>().join(",\n"));
            }
            // O nome do ambiente é o do arquivo.
            let base: String = e.nome.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect::<String>().trim().trim_end_matches('.').to_owned();
            let base = if base.is_empty() { "Ambiente".to_owned() } else { base };
            let nome = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} {n}") }).find(|n| !nomes.contains(&n.to_lowercase())).unwrap();
            nomes.insert(nome.to_lowercase());
            if ambientes.iter().any(|e| e.valores.iter().any(|l| l.secreta && !l.valor.is_empty())) {
                a.por("O Bruno não guarda valor secreto em arquivo, só o nome dele", "");
            }
            gravar(&p.join("environments").join(format!("{nome}.bru")), &(if s.is_empty() { "vars {\n}\n".to_owned() } else { s.trim_end().to_owned() + "\n" }))?;
        }
    }
    Ok(())
}
