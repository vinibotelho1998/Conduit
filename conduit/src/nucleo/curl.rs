//! Entende um comando copiado: curl do bash, do PowerShell e do cmd, o `fetch` do navegador, o
//! `Invoke-WebRequest` e o pedido HTTP cru. O que não entende volta numa lista, e não some calado.
use super::modelo::{Auth, Corpo, Linha, Modo, Request, TipoDeAuth, codificar_pares, ler_query, partir_url};
use serde_json::Value;

#[derive(Debug)]
pub struct Lido {
    pub request: Request,
    pub ignorados: Vec<String>,
}

/// Se o texto tem cara de comando, para a barra de endereço saber o que fazer ao colar.
pub fn parece(t: &str) -> bool {
    let t = t.trim_start().trim_start_matches(['$', '>', '`', ' ']);
    let primeira = t.split_whitespace().next().unwrap_or_default().to_lowercase();
    matches!(primeira.as_str(), "curl" | "curl.exe" | "invoke-webrequest" | "invoke-restmethod" | "iwr" | "irm")
        || t.starts_with("fetch(")
        || t.starts_with("await fetch(")
        || t.starts_with("$session = New-Object")
        || t.lines().next().is_some_and(|l| l.trim_end().ends_with(" HTTP/1.1") || l.trim_end().ends_with(" HTTP/2"))
}

pub fn ler(t: &str) -> Result<Lido, String> {
    let t = t.trim().trim_matches('`').trim().trim_start_matches("$ ").trim_start_matches("> ");
    if t.starts_with("fetch(") || t.starts_with("await fetch(") {
        return ler_fetch(t);
    }
    if t.lines().next().is_some_and(|l| l.trim_end().ends_with(" HTTP/1.1") || l.trim_end().ends_with(" HTTP/2")) {
        return ler_cru(t);
    }
    let power = t.to_lowercase().contains("invoke-webrequest") || t.to_lowercase().contains("invoke-restmethod") || t.starts_with("iwr ") || t.starts_with("irm ");
    if power {
        return ler_invoke(t);
    }
    if !parece(t) {
        return Err("O texto não começa com curl nem com fetch.".into());
    }
    montar(&pedacos(t))
}

/// Separa os argumentos do jeito do terminal de onde o comando veio.
fn pedacos(t: &str) -> Vec<String> {
    let cmd = t.contains("^\"") || t.lines().any(|l| l.trim_end().ends_with('^'));
    let power = !cmd && t.lines().any(|l| l.trim_end().ends_with('`'));
    let t = if cmd { sem_acento_circunflexo(t) } else { t.replace("\r\n", "\n") };
    let c: Vec<char> = t.chars().collect();
    let mut v = Vec::new();
    let mut a: Option<String> = None;
    let mut i = 0;
    while i < c.len() {
        let x = c[i];
        let seguinte = c.get(i + 1).copied();
        match x {
            '\\' if cmd => {
                // No Windows a barra só escapa aspas.
                if seguinte == Some('"') {
                    a.get_or_insert_default().push('"');
                    i += 1;
                } else {
                    a.get_or_insert_default().push('\\');
                }
            }
            '\\' if !power => {
                match seguinte {
                    Some('\n') => {}
                    Some(s) => a.get_or_insert_default().push(s),
                    None => {}
                }
                i += 1;
            }
            '`' if power => {
                match seguinte {
                    Some('\n') => {}
                    Some(s) => a.get_or_insert_default().push(s),
                    None => {}
                }
                i += 1;
            }
            '$' if !cmd && !power && seguinte == Some('\'') => {
                i += 2;
                let s = a.get_or_insert_default();
                while i < c.len() && c[i] != '\'' {
                    if c[i] == '\\' {
                        i += 1;
                        i += escape(&c[i..], s);
                    } else {
                        s.push(c[i]);
                        i += 1;
                    }
                }
            }
            '\'' if !cmd => {
                let s = a.get_or_insert_default();
                i += 1;
                while i < c.len() {
                    if c[i] == '\'' {
                        // No PowerShell duas aspas simples são uma.
                        if power && c.get(i + 1) == Some(&'\'') {
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    s.push(c[i]);
                    i += 1;
                }
            }
            '"' => {
                let s = a.get_or_insert_default();
                i += 1;
                while i < c.len() && c[i] != '"' {
                    let escapa = if power { '`' } else { '\\' };
                    if c[i] == escapa && c.get(i + 1).is_some_and(|n| if cmd { matches!(n, '"' | '\\') } else { power || matches!(n, '"' | '\\' | '$' | '`' | '\n') }) {
                        i += 1;
                        match c[i] {
                            '\n' => {}
                            'n' if power => s.push('\n'),
                            'r' if power => s.push('\r'),
                            't' if power => s.push('\t'),
                            n => s.push(n),
                        }
                    } else {
                        s.push(c[i]);
                    }
                    i += 1;
                }
            }
            x if x.is_whitespace() => v.extend(a.take()),
            x => a.get_or_insert_default().push(x),
        }
        i += 1;
    }
    v.extend(a);
    v
}

/// Um escape do `$'...'`. Devolve quantas letras ele ocupou.
fn escape(c: &[char], s: &mut String) -> usize {
    let hex = |de: usize, max: usize| {
        let h: String = c[de.min(c.len())..].iter().take(max).take_while(|c| c.is_ascii_hexdigit()).collect();
        (u32::from_str_radix(&h, 16).unwrap_or(0), h.len())
    };
    match c.first() {
        Some('n') => s.push('\n'),
        Some('r') => s.push('\r'),
        Some('t') => s.push('\t'),
        Some('u') => {
            let (mut n, mut k) = hex(1, 4);
            if (0xd800..0xdc00).contains(&n) && c.get(k + 1) == Some(&'\\') && c.get(k + 2) == Some(&'u') {
                let (b, k2) = hex(k + 3, 4);
                n = 0x10000 + ((n - 0xd800) << 10) + (b.wrapping_sub(0xdc00) & 0x3ff);
                k += 2 + k2;
            }
            s.push(char::from_u32(n).unwrap_or('\u{fffd}'));
            return 1 + k;
        }
        Some('x') => {
            let (n, k) = hex(1, 2);
            s.push(char::from_u32(n).unwrap_or('\u{fffd}'));
            return 1 + k;
        }
        Some(x) => s.push(*x),
        None => return 0,
    }
    1
}

fn sem_acento_circunflexo(t: &str) -> String {
    let c: Vec<char> = t.replace("\r\n", "\n").chars().collect();
    let mut s = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '^' && i + 1 < c.len() {
            i += 1;
            if c[i] == '\n' {
                // Seguida de outra quebra, a segunda é de verdade.
                if c.get(i + 1) == Some(&'\n') {
                    s.push('\n');
                    i += 1;
                }
            } else {
                s.push(c[i]);
            }
        } else {
            s.push(c[i]);
        }
        i += 1;
    }
    s
}

/// Opções que não mudam o pedido.
const RUIDO: [&str; 26] = [
    "--compressed", "--silent", "--show-error", "--verbose", "--include", "--no-buffer", "--progress-bar", "--fail", "--ipv4", "--ipv6", "--http1.1", "--http2", "--http1.0", "--globoff", "--no-progress-meter", "--fail-with-body", "--tlsv1.2", "--tlsv1.3", "--location-trusted", "--no-keepalive", "--path-as-is", "--http2-prior-knowledge", "--http3", "--ssl-no-revoke", "--remote-name", "--tcp-nodelay",
];
/// As que levam um valor e não dizem respeito ao pedido.
const COM_VALOR: [&str; 12] = ["--output", "--write-out", "--connect-timeout", "--retry", "--retry-delay", "--retry-max-time", "--dump-header", "--cookie-jar", "--trace", "--trace-ascii", "--limit-rate", "--stderr"];

fn montar(v: &[String]) -> Result<Lido, String> {
    // As curtas viram longas, com o valor grudado separado: `-XPOST`, `-sSL`, `-H'a: b'`.
    let mut args: Vec<String> = Vec::new();
    let mut i = 1;
    while i < v.len() {
        let a = &v[i];
        i += 1;
        if let Some(longa) = a.strip_prefix("--") {
            match longa.split_once('=').filter(|(n, _)| ["request", "header", "data", "data-raw", "url", "user", "json"].contains(n)) {
                Some((n, x)) => args.extend([format!("--{n}"), x.to_owned()]),
                None => args.push(a.clone()),
            }
            continue;
        }
        let Some(curtas) = a.strip_prefix('-').filter(|c| !c.is_empty()) else {
            args.push(a.clone());
            continue;
        };
        let letras: Vec<char> = curtas.chars().collect();
        for (n, l) in letras.iter().enumerate() {
            let resto: String = letras[n + 1..].iter().collect();
            let (longa, valor) = match l {
                'X' => ("--request", true),
                'H' => ("--header", true),
                'd' => ("--data", true),
                'F' => ("--form", true),
                'u' => ("--user", true),
                'b' => ("--cookie", true),
                'A' => ("--user-agent", true),
                'e' => ("--referer", true),
                'm' => ("--max-time", true),
                'x' => ("--proxy", true),
                'T' => ("--upload-file", true),
                'E' => ("--cert", true),
                'o' => ("--output", true),
                'w' => ("--write-out", true),
                'D' => ("--dump-header", true),
                'c' => ("--cookie-jar", true),
                'k' => ("--insecure", false),
                'L' => ("--location", false),
                'G' => ("--get", false),
                'I' => ("--head", false),
                's' | 'S' | 'v' | 'i' | '#' | 'f' | '4' | '6' | 'N' | 'g' | '0' | 'O' | 'q' | 'n' => ("--silent", false),
                _ => {
                    args.push(format!("-{l}"));
                    continue;
                }
            };
            args.push(longa.into());
            if valor {
                if !resto.is_empty() {
                    args.push(resto);
                }
                break;
            }
        }
    }

    let mut r = Request { ajustes: super::modelo::Ajustes { seguir: false, ..Default::default() }, ..Default::default() };
    let mut ignorados = Vec::new();
    let mut metodo = None;
    let (mut corpos, mut partes, mut urls) = (Vec::<String>::new(), Vec::<Linha>::new(), Vec::<String>::new());
    let (mut na_query, mut com_corpo, mut so_cabeca, mut e_json, mut cru) = (false, false, false, false, false);
    let mut arquivo = None;
    let mut it = args.into_iter().peekable();
    while let Some(a) = it.next() {
        let mut valor = || it.next().unwrap_or_default();
        match a.as_str() {
            "--request" => metodo = Some(valor().to_uppercase()),
            "--url" => urls.push(valor()),
            "--header" => {
                let h = valor();
                let (k, x) = h.split_once(':').or_else(|| h.split_once(';')).unwrap_or((&h, ""));
                if !k.trim().is_empty() && !h.starts_with('@') {
                    r.headers.push(Linha::nova(k.trim(), x.trim()));
                }
            }
            "--data" | "--data-binary" | "--data-ascii" | "--data-raw" | "--data-urlencode" | "--json" => {
                let d = valor();
                com_corpo = true;
                e_json |= a == "--json";
                cru |= a == "--data-binary";
                if let Some(f) = d.strip_prefix('@').filter(|_| a != "--data-raw") {
                    arquivo = Some(f.to_owned());
                } else if a == "--data-urlencode" {
                    let (k, x) = d.split_once('=').unwrap_or(("", &d));
                    corpos.push(if k.is_empty() { super::modelo::codificar(x) } else { codificar_pares([(k, x)]).split_once('=').map(|(_, x)| format!("{k}={x}")).unwrap_or_default() });
                } else {
                    corpos.push(d);
                }
            }
            "--form" | "--form-string" => {
                let f = valor();
                com_corpo = true;
                let (k, x) = f.split_once('=').unwrap_or((&f, ""));
                let de_arquivo = a == "--form" && x.starts_with(['@', '<']);
                let x = if a == "--form" { x.split(";type=").next().unwrap_or(x) } else { x };
                let mut l = Linha::nova(k, if de_arquivo { x[1..].split(";filename=").next().unwrap_or_default().trim_matches('"') } else { x });
                l.virar_arquivo(de_arquivo);
                partes.push(l);
            }
            "--upload-file" => {
                arquivo = Some(valor());
                metodo.get_or_insert("PUT".to_owned());
            }
            "--user" => {
                let u = valor();
                let (n, s) = u.split_once(':').unwrap_or((&u, ""));
                r.auth = Auth::nova(TipoDeAuth::Basic, &[("username", n), ("password", s)]);
            }
            "--oauth2-bearer" => r.auth = Auth::nova(TipoDeAuth::Bearer, &[("token", &valor())]),
            "--cookie" => r.headers.push(Linha::nova("Cookie", valor())),
            "--user-agent" => r.headers.push(Linha::nova("User-Agent", valor())),
            "--referer" => r.headers.push(Linha::nova("Referer", valor())),
            "--insecure" => r.ajustes.conferir = false,
            "--location" | "--location-trusted" => r.ajustes.seguir = true,
            "--max-time" => r.ajustes.limite = valor().parse().ok().filter(|n: &f64| n.is_finite() && *n > 0.).unwrap_or(0.),
            "--get" => na_query = true,
            "--head" => so_cabeca = true,
            x if RUIDO.contains(&x) => {}
            x if COM_VALOR.contains(&x) => drop(valor()),
            x if x.starts_with('-') && x.len() > 1 => {
                let leva = it.peek().is_some_and(|p| !p.starts_with('-') && !p.contains("://"));
                ignorados.push(if leva { format!("{x} {}", it.next().unwrap()) } else { x.to_owned() });
            }
            _ => urls.push(a),
        }
    }
    let url = urls.into_iter().next().ok_or("Não achei o endereço no comando.")?;
    r.url = if url.contains("://") || url.starts_with("{{") { url } else { format!("http://{url}") };
    r.separar_query();
    let texto = corpos.join(if e_json { "" } else { "&" });
    if na_query && !texto.is_empty() {
        r.params.extend(ler_query(&texto));
    } else if !partes.is_empty() {
        // O curl escolhe a fronteira do multipart, e a de um comando copiado não serve mais.
        r.headers.retain(|h| !(h.chave.eq_ignore_ascii_case("content-type") && h.valor.contains("multipart")));
        r.corpo = Corpo { modo: Modo::Partes, partes, ..Default::default() };
    } else if let Some(a) = arquivo {
        r.corpo = Corpo { modo: Modo::Arquivo, arquivo: a, ..Default::default() };
        if !cru && metodo.as_deref() != Some("PUT") && !tem(&r, "content-type") {
            r.headers.push(Linha::nova("Content-Type", if e_json { "application/json" } else { "application/x-www-form-urlencoded" }));
        }
    } else if com_corpo && !texto.is_empty() {
        r.corpo = corpo_de(&r, texto, e_json);
    }
    r.metodo = metodo.unwrap_or_else(|| if so_cabeca { "HEAD" } else if com_corpo && !na_query { "POST" } else { "GET" }.into());
    Ok(Lido { request: r, ignorados })
}

fn tem(r: &Request, header: &str) -> bool {
    r.headers.iter().any(|h| h.chave.eq_ignore_ascii_case(header))
}

/// O jeito do corpo, pelo Content-Type ou pela cara. Sem nenhum dos dois o curl manda formulário.
fn corpo_de(r: &Request, texto: String, json: bool) -> Corpo {
    let tipo = r.headers.iter().find(|h| h.chave.eq_ignore_ascii_case("content-type")).map(|h| h.valor.to_lowercase()).unwrap_or_default();
    let cara_de_json = tipo.is_empty() && texto.trim_start().starts_with(['{', '[']);
    if tipo.contains("json") || json || cara_de_json {
        let v: Value = serde_json::from_str(&texto).unwrap_or_default();
        let graphql = v.as_object().is_some_and(|m| m.get("query").is_some_and(|q| q.as_str().is_some_and(|q| q.contains('{'))) && m.keys().all(|k| ["query", "variables"].contains(&k.as_str())));
        if graphql {
            let j = super::json::Json::ler(&*texto).ok();
            let variaveis = j.and_then(|j| Some(j.escrever(*j.buscar("variables").ok()?.first()?, true))).filter(|v| v != "{}" && v != "null").unwrap_or_default();
            return Corpo { variaveis, ..Corpo::novo(Modo::GraphQl, v["query"].as_str().unwrap_or_default()) };
        }
        return Corpo::novo(Modo::Json, texto);
    }
    Corpo::novo(if tipo.is_empty() || tipo.contains("urlencoded") { Modo::Formulario } else { Modo::Texto }, texto)
}

/// `fetch("url", { "headers": {...}, "body": "...", "method": "POST" });`
fn ler_fetch(t: &str) -> Result<Lido, String> {
    let dentro = t.split_once("fetch(").map(|(_, r)| r).unwrap_or_default().trim_end().trim_end_matches(';').trim_end().trim_end_matches(')');
    let mut partes = serde_json::Deserializer::from_str(dentro).into_iter::<String>();
    let url = partes.next().and_then(Result::ok).ok_or("Não achei o endereço dentro do fetch.")?;
    let resto = dentro[partes.byte_offset()..].trim_start().trim_start_matches(',').trim();
    let v: Value = if resto.is_empty() { Value::Null } else { serde_json::from_str(resto).map_err(|_| "Só entendo o fetch copiado do navegador, com as opções em JSON.")? };
    let mut r = Request::novo(v["method"].as_str().unwrap_or("GET"), &url);
    r.separar_query();
    r.headers = v["headers"].as_object().into_iter().flatten().map(|(k, v)| Linha::nova(k, v.as_str().unwrap_or_default())).collect();
    if let Some(e) = v["referrer"].as_str().filter(|e| e.starts_with("http")) {
        r.headers.push(Linha::nova("Referer", e));
    }
    if let Some(b) = v["body"].as_str().filter(|b| !b.is_empty()) {
        r.corpo = corpo_de(&r, b.into(), false);
    }
    Ok(Lido { request: r, ignorados: Vec::new() })
}

/// O pedido como passa na rede, copiado de um registro.
fn ler_cru(t: &str) -> Result<Lido, String> {
    let t = t.replace("\r\n", "\n");
    let (cabeca, corpo) = t.split_once("\n\n").unwrap_or((&t, ""));
    let mut linhas = cabeca.lines();
    let mut p = linhas.next().unwrap_or_default().split_whitespace();
    let (metodo, alvo) = (p.next().unwrap_or("GET"), p.next().unwrap_or("/"));
    let headers: Vec<Linha> = linhas.filter_map(|l| l.split_once(':')).map(|(k, v)| Linha::nova(k.trim(), v.trim())).collect();
    let host = headers.iter().find(|h| h.chave.eq_ignore_ascii_case("host")).map(|h| h.valor.clone());
    let url = if alvo.contains("://") { alvo.to_owned() } else { format!("https://{}{alvo}", host.ok_or("Falta o header Host para saber o endereço.")?) };
    let mut r = Request::novo(metodo, &url);
    r.separar_query();
    r.headers = headers.into_iter().filter(|h| !["host", "content-length", "connection"].contains(&h.chave.to_lowercase().as_str())).collect();
    if !corpo.trim().is_empty() {
        r.corpo = corpo_de(&r, corpo.trim_end().into(), false);
    }
    Ok(Lido { request: r, ignorados: Vec::new() })
}

/// `Invoke-WebRequest -Uri "..." -Method POST -Headers @{ "a"="b" } -Body "..."`
fn ler_invoke(t: &str) -> Result<Lido, String> {
    let baixo = t.to_lowercase();
    let i = ["invoke-webrequest", "invoke-restmethod", "iwr ", "irm "].iter().filter_map(|n| baixo.find(n)).min().unwrap_or(0);
    // O `@{ }` dos headers vira um pedaço só, e o resto separa como no terminal.
    let resto = &t[i..];
    let (antes, headers, depois) = match resto.find("@{") {
        Some(a) => {
            let fim = fecha(&resto[a + 2..]).ok_or("Os headers não fecham as chaves.")?;
            (&resto[..a], &resto[a + 2..a + 2 + fim], &resto[a + 3 + fim..])
        }
        None => (resto, "", ""),
    };
    let v = pedacos(&format!("{antes} \"@headers\" {depois} `\n"));
    let mut r = Request::novo("GET", "");
    let mut ignorados = Vec::new();
    let mut corpo = None;
    let mut tipo = None;
    let mut it = v.into_iter().skip(1);
    while let Some(a) = it.next() {
        match a.to_lowercase().as_str() {
            "-uri" => r.url = it.next().unwrap_or_default(),
            "-method" => r.metodo = it.next().unwrap_or_default().to_uppercase(),
            "-headers" => drop(it.next()),
            "-body" => corpo = it.next(),
            "-contenttype" => tipo = it.next(),
            "-skipcertificatecheck" => r.ajustes.conferir = false,
            "-usebasicparsing" | "-skiphttperrorcheck" | "@headers" => {}
            "-websession" | "-outfile" => drop(it.next()),
            x if x.starts_with('-') => ignorados.push(a),
            _ if r.url.is_empty() => r.url = a,
            _ => ignorados.push(a),
        }
    }
    if r.url.is_empty() {
        return Err("Não achei o endereço no comando.".into());
    }
    r.separar_query();
    for l in fora_das_aspas(headers) {
        let p = pedacos(&format!("{} `\n", l.replacen('=', " ", 1)));
        // O `=` está dentro das aspas quando a chave não tem espaço em volta.
        if let [k, v @ ..] = &p[..]
            && !k.trim().is_empty()
        {
            r.headers.push(Linha::nova(k.as_str(), v.join(" ")));
        }
    }
    if let Some(t) = tipo.filter(|_| !tem(&r, "content-type")) {
        r.headers.push(Linha::nova("Content-Type", t));
    }
    if let Some(b) = corpo {
        r.corpo = corpo_de(&r, b, false);
        if r.metodo == "GET" {
            r.metodo = "POST".into();
        }
    }
    Ok(Lido { request: r, ignorados })
}

/// Separa em quebra de linha e ponto e vírgula, menos dentro das aspas.
fn fora_das_aspas(t: &str) -> Vec<&str> {
    let (mut v, mut aspas, mut de) = (Vec::new(), None, 0);
    for (i, c) in t.char_indices() {
        match (aspas, c) {
            (None, '"' | '\'') => aspas = Some(c),
            (Some(a), c) if a == c => aspas = None,
            (None, '\n' | ';') => {
                v.push(&t[de..i]);
                de = i + 1;
            }
            _ => {}
        }
    }
    v.push(&t[de..]);
    v
}

fn fecha(t: &str) -> Option<usize> {
    let mut aspas = None;
    for (i, c) in t.char_indices() {
        match (aspas, c) {
            (None, '"' | '\'') => aspas = Some(c),
            (Some(a), c) if a == c => aspas = None,
            (None, '}') => return Some(i),
            _ => {}
        }
    }
    None
}

/// Um resumo de uma linha do que veio.
pub fn resumo(r: &Request) -> String {
    let (url, _) = partir_url(&r.url);
    let mut v = vec![format!("{} {url}", r.metodo)];
    let mut por = |n: usize, um: &str, varios: &str| {
        if n > 0 {
            v.push(base::texto::plural(n, um, varios));
        }
    };
    por(r.params.len(), "param", "params");
    por(r.headers.len(), "header", "headers");
    if r.corpo.modo != Modo::Nenhum {
        v.push(format!("corpo {}", r.corpo.modo.nome()));
    }
    v.join(", ")
}

#[cfg(test)]
mod testes {
    use super::*;

    fn h(r: &Request) -> Vec<(&str, &str)> {
        r.headers.iter().map(|h| (h.chave.as_str(), h.valor.as_str())).collect()
    }

    #[test]
    fn do_bash() {
        let l = ler("curl -sSL -XPOST 'https://a.b/c?x=1&y=jo%C3%A3o' \\\n  -H 'Content-Type: application/json' -H\"A: b c\" \\\n --data-raw $'{\"a\":\"it\\'s \\u00e7\\n\"}' -u user:pa:ss -k -m 5 --compressed --estranho valor").unwrap();
        let r = &l.request;
        assert_eq!((r.metodo.as_str(), r.url.as_str()), ("POST", "https://a.b/c"));
        assert_eq!(r.params[1].valor, "joão");
        assert_eq!(h(r), [("Content-Type", "application/json"), ("A", "b c")]);
        assert_eq!((r.corpo.modo, r.corpo.texto.as_str()), (Modo::Json, "{\"a\":\"it's ç\n\"}"));
        assert_eq!((r.auth.campo("password").as_str(), r.ajustes.conferir, r.ajustes.seguir, r.ajustes.limite), ("pa:ss", false, true, 5.));
        assert_eq!(l.ignorados, ["--estranho valor"]);
        let r = ler("curl a.com -d a=1 -d 'b=2 3' --data-urlencode 'c=é&'").unwrap().request;
        assert_eq!((r.metodo.as_str(), r.url.as_str(), r.corpo.modo, r.corpo.texto.as_str()), ("POST", "http://a.com", Modo::Formulario, "a=1&b=2 3&c=%C3%A9%26"));
        let r = ler("curl -G a.com -d a=1 -d b=2").unwrap().request;
        assert_eq!((r.metodo.as_str(), r.params.len(), r.corpo.modo), ("GET", 2, Modo::Nenhum));
        let r = ler("curl a.com -F nota=@/tmp/a.pdf -F 'x=1;type=text/plain'").unwrap().request;
        assert!(r.corpo.modo == Modo::Partes && r.corpo.partes[0].e_arquivo() && r.corpo.partes[0].valor == "/tmp/a.pdf" && r.corpo.partes[1].valor == "1");
        let r = ler("curl a.com --data-binary @x.json").unwrap().request;
        assert_eq!((r.corpo.modo, r.corpo.arquivo.as_str(), r.metodo.as_str()), (Modo::Arquivo, "x.json", "POST"));
        assert_eq!(ler("curl -I a.com").unwrap().request.metodo, "HEAD");
        assert!(ler("curl -v").is_err() && ler("oi").is_err());
        assert_eq!(ler("curl 'http://a.com").unwrap().request.url, "http://a.com");
    }

    #[test]
    fn do_windows() {
        let l = ler("curl ^\"https://a.b/c?x=1^&y=2^\" ^\r\n  -H ^\"accept: */*^\" ^\r\n  --data-raw ^\"^{^\\^\"a^\\^\":^\\^\"b^%c^\\^\"^}^\"").unwrap();
        assert_eq!((l.request.url.as_str(), l.request.params.len(), l.request.corpo.texto.as_str()), ("https://a.b/c", 2, "{\"a\":\"b%c\"}"));
        let l = ler("curl.exe 'http://a.b' `\r\n -H 'A: it''s' `\r\n -d \"x=`\"1`\"\"").unwrap();
        assert_eq!((h(&l.request), l.request.corpo.texto.as_str()), (vec![("A", "it's")], "x=\"1\""));
    }

    #[test]
    fn do_navegador() {
        let l = ler("fetch(\"https://a.b/graphql?z=1\", {\n  \"headers\": {\"content-type\": \"application/json\"},\n  \"referrer\": \"https://a.b/\",\n  \"body\": \"{\\\"query\\\":\\\"query { a }\\\",\\\"variables\\\":{\\\"i\\\":1}}\",\n  \"method\": \"POST\"\n});").unwrap().request;
        assert_eq!((l.corpo.modo, l.corpo.texto.as_str(), l.corpo.variaveis.as_str()), (Modo::GraphQl, "query { a }", "{\n  \"i\": 1\n}"));
        assert_eq!(l.headers.len(), 2);
        let l = ler("$session = New-Object Microsoft.PowerShell.Commands.WebRequestSession\n$session.UserAgent = \"x\"\nInvoke-WebRequest -UseBasicParsing -Uri \"https://a.b/c\" `\n-Method \"PUT\" `\n-WebSession $session `\n-Headers @{\n\"accept\"=\"text/html; q=0.9\"\n  \"x-a\"=\"1=2\"\n} `\n-ContentType \"application/json\" `\n-Body \"{`\"a`\":1}\"").unwrap().request;
        assert_eq!((l.metodo.as_str(), l.url.as_str(), l.corpo.texto.as_str()), ("PUT", "https://a.b/c", "{\"a\":1}"));
        assert_eq!(h(&l), [("accept", "text/html; q=0.9"), ("x-a", "1=2"), ("Content-Type", "application/json")]);
        let l = ler("POST /x?a=1 HTTP/1.1\r\nHost: a.b\r\nContent-Type: text/xml\r\nContent-Length: 4\r\n\r\n<a/>\r\n").unwrap().request;
        assert_eq!((l.url.as_str(), l.corpo.modo, l.corpo.texto.as_str(), l.headers.len()), ("https://a.b/x", Modo::Texto, "<a/>", 1));
        assert!(parece(" curl x") && parece("$ curl x") && !parece("curling") && !parece("https://a.b"));
    }
}
