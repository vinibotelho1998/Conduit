//! O request como código, para colar em outro lugar. O segredo sai como `{{nome}}`, a não ser que
//! se peça o valor: código gerado acaba em chat e em ticket.
use super::{envio::Preparado, http::header, json::Json};
use base::codigo::Linguagem as Cores;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize)]
pub enum Linguagem {
    #[default]
    Curl,
    CurlCmd,
    PowerShell,
    Requests,
    Httpx,
    Fetch,
    Axios,
    Java,
    CSharp,
    Go,
    Cru,
}

impl Linguagem {
    pub const TODAS: [Self; 11] = [Self::Curl, Self::CurlCmd, Self::PowerShell, Self::Requests, Self::Httpx, Self::Fetch, Self::Axios, Self::Java, Self::CSharp, Self::Go, Self::Cru];

    pub fn nome(self) -> &'static str {
        match self {
            Self::Curl => "curl",
            Self::CurlCmd => "curl no Prompt do Windows",
            Self::PowerShell => "PowerShell",
            Self::Requests => "Python com requests",
            Self::Httpx => "Python com httpx",
            Self::Fetch => "JavaScript com fetch",
            Self::Axios => "Node com axios",
            Self::Java => "Java com HttpClient",
            Self::CSharp => "C# com HttpClient",
            Self::Go => "Go com net/http",
            Self::Cru => "HTTP cru",
        }
    }

    pub fn cores(self) -> Option<&'static Cores> {
        Cores::do_nome(match self {
            Self::Curl | Self::CurlCmd => "bash",
            Self::PowerShell => "powershell",
            Self::Requests | Self::Httpx => "python",
            Self::Fetch | Self::Axios => "javascript",
            Self::Java => "java",
            Self::CSharp => "csharp",
            Self::Go => "go",
            Self::Cru => "http",
        })
    }
}

pub fn gerar(l: Linguagem, p: &Preparado) -> String {
    let partes = !p.partes.is_empty();
    // A fronteira do multipart é de quem envia, então o header dela não vai para o código.
    let headers: Vec<(&str, &str)> = p.pedido.headers.iter().filter(|(k, v)| !(partes && k.eq_ignore_ascii_case("content-type") && v.starts_with("multipart/"))).map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let d = Dados {
        metodo: &p.pedido.metodo,
        url: &p.pedido.url,
        tipo: header(&p.pedido.headers, "content-type"),
        headers,
        corpo: p.corpo.as_deref().filter(|c| !c.is_empty()),
        partes: &p.partes,
        arquivo: p.arquivo.as_deref().map(Path::to_string_lossy).map(|a| a.into_owned()),
        seguir: p.pedido.seguir,
        conferir: p.pedido.conferir,
        limite: p.pedido.limite.map(|l| l.as_secs_f64()),
    };
    match l {
        Linguagem::Curl => d.curl(&aspas_sh, " \\\n"),
        Linguagem::CurlCmd => d.curl(&aspas_cmd, " ^\n"),
        Linguagem::PowerShell => d.power_shell(),
        Linguagem::Requests => d.python(false),
        Linguagem::Httpx => d.python(true),
        Linguagem::Fetch => d.fetch(),
        Linguagem::Axios => d.axios(),
        Linguagem::Java => d.java(),
        Linguagem::CSharp => d.csharp(),
        Linguagem::Go => d.go(),
        Linguagem::Cru => d.cru(),
    }
}

struct Dados<'a> {
    metodo: &'a str,
    url: &'a str,
    tipo: Option<&'a str>,
    headers: Vec<(&'a str, &'a str)>,
    corpo: Option<&'a str>,
    partes: &'a [(String, String, bool)],
    arquivo: Option<String>,
    seguir: bool,
    conferir: bool,
    limite: Option<f64>,
}

fn aspas_sh(t: &str) -> String {
    if !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"@%+=:,./-_".contains(&b)) {
        return t.into();
    }
    format!("'{}'", t.replace('\'', "'\\''"))
}

/// O cmd e o programa leem aspas cada um do seu jeito, então tudo que é estranho leva `^`.
fn aspas_cmd(t: &str) -> String {
    if !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"@+=:,./-_".contains(&b)) {
        return t.into();
    }
    let mut s = String::from("^\"");
    let mut c = t.replace("\r\n", "\n").replace('\\', "\\\\").replace('"', "\\\"").chars().peekable().collect::<Vec<_>>().into_iter().peekable();
    while let Some(x) = c.next() {
        match x {
            '\n' => s += "^\n\n",
            '%' if c.peek().is_some_and(|n| n.is_ascii_alphanumeric() || *n == '_') => s += "^%^",
            x if x.is_ascii_alphanumeric() || !x.is_ascii() || "\t _-:=+~'/.,?;()*`".contains(x) => s.push(x),
            x => {
                s.push('^');
                s.push(x);
            }
        }
    }
    s + "^\""
}

fn aspas_ps(t: &str) -> String {
    // Aspas curvas também fecham texto no PowerShell.
    let mut s = String::from("'");
    for c in t.chars() {
        if matches!(c, '\'' | '‘' | '’' | '‚' | '‛') {
            s.push(c);
        }
        s.push(c);
    }
    s + "'"
}

/// Texto entre aspas duplas. O JSON escapa igual a Python, JavaScript, Java, C# e Go.
fn aspas(t: &str) -> String {
    serde_json::to_string(t).unwrap_or_default().replace('\u{7f}', "\\u007f").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
}

/// Se o texto pode ir em bloco de várias linhas sem a linguagem mexer nele.
fn em_bloco(t: &str) -> bool {
    t.contains('\n') && !t.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
}

fn em_python(t: &str) -> String {
    if !em_bloco(t) {
        return aspas(t);
    }
    let miolo = t.trim_end_matches('"');
    format!("\"\"\"{}{}\"\"\"", miolo.replace('\\', "\\\\").replace("\"\"\"", "\\\"\\\"\\\""), "\\\"".repeat(t.len() - miolo.len()))
}

fn em_js(t: &str) -> String {
    if !em_bloco(t) {
        return aspas(t);
    }
    format!("`{}`", t.replace('\\', "\\\\").replace('`', "\\`").replace("${", "\\${"))
}

/// O JSON como objeto, quando o JavaScript não muda nenhum número dele.
fn objeto_js(t: &str) -> Option<String> {
    let j = Json::ler(t).ok()?;
    if !t.trim_start().starts_with(['{', '[']) || !numeros_iguais(&serde_json::from_str(t).ok()?) || !sem_repetir(&j) {
        return None;
    }
    Some(j.arrumado())
}

fn sem_repetir(j: &Json) -> bool {
    // Chave repetida some num objeto, e `__proto__` não é uma chave comum.
    fn no(j: &Json, i: usize) -> bool {
        let mut chaves: Vec<String> = Vec::new();
        for f in j.filhos(i) {
            let k = j.chave(f);
            if let Some(k) = k {
                chaves.push(k.to_string());
            }
            if !no(j, f) {
                return false;
            }
        }
        let n = chaves.len();
        let proto = chaves.iter().any(|k| k == "__proto__");
        chaves.sort();
        chaves.dedup();
        chaves.len() == n && !proto
    }
    no(j, 0)
}

fn numeros_iguais(v: &serde_json::Value) -> bool {
    use serde_json::Value::*;
    match v {
        Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => i.unsigned_abs() < 1 << 53,
            (_, Some(f)) if !n.is_u64() => (1e-6..1e15).contains(&f.abs()) && f.fract() != 0.,
            _ => false,
        },
        Array(v) => v.iter().all(numeros_iguais),
        Object(m) => m.values().all(numeros_iguais),
        _ => true,
    }
}

fn nome_do_arquivo(t: &str) -> &str {
    t.rsplit(['/', '\\']).next().unwrap_or(t)
}

fn recuar(t: &str, n: usize) -> String {
    t.replace('\n', &format!("\n{}", " ".repeat(n)))
}

fn segundos(n: f64) -> String {
    if n.fract() == 0. { format!("{n:.0}") } else { format!("{n}") }
}

impl Dados<'_> {
    fn com_corpo(&self) -> bool {
        self.corpo.is_some() || self.arquivo.is_some() || !self.partes.is_empty()
    }

    fn curl(&self, q: &dyn Fn(&str) -> String, junta: &str) -> String {
        let mut v = vec!["curl".to_owned()];
        // Sem corpo o curl já manda GET, e com corpo já manda POST.
        let natural = if self.com_corpo() { "POST" } else { "GET" };
        if self.metodo == "HEAD" && !self.com_corpo() {
            v[0] += " -I";
        } else if self.metodo != natural {
            v[0] += &format!(" -X {}", q(self.metodo));
        }
        // Chaves e colchetes no endereço são lista para o curl.
        if self.url.contains(['{', '}', '[', ']']) {
            v[0] += " -g";
        }
        v[0] += &format!(" {}", q(self.url));
        for (k, x) in &self.headers {
            v.push(format!("  -H {}", q(&if x.is_empty() { format!("{k};") } else { format!("{k}: {x}") })));
        }
        // Sem Content-Type o curl põe o de formulário por conta dele.
        if self.partes.is_empty() && self.com_corpo() && self.tipo.is_none() {
            v.push(format!("  -H {}", q("Content-Type:")));
        }
        for (k, x, arquivo) in self.partes {
            v.push(if *arquivo { format!("  -F {}", q(&format!("{k}=@\"{}\"", x.replace('\\', "\\\\").replace('"', "\\\"")))) } else { format!("  --form-string {}", q(&format!("{k}={x}"))) });
        }
        if let Some(a) = &self.arquivo {
            v.push(format!("  --data-binary {}", q(&format!("@{a}"))));
        } else if let Some(c) = self.corpo {
            v.push(format!("  --data-raw {}", q(c)));
        }
        let mut fim: Vec<String> = Vec::new();
        if self.seguir {
            fim.push("-L".into());
        }
        if !self.conferir {
            fim.push("-k".into());
        }
        if let Some(l) = self.limite {
            fim.push(format!("-m {}", segundos(l)));
        }
        if !fim.is_empty() {
            v.push(format!("  {}", fim.join(" ")));
        }
        v.join(junta)
    }

    fn power_shell(&self) -> String {
        let mut v = Vec::new();
        let mut chamada = format!("Invoke-RestMethod -Method {} -Uri {}", self.metodo, aspas_ps(self.url));
        if !["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "MERGE"].contains(&self.metodo) {
            chamada = format!("Invoke-RestMethod -CustomMethod {} -Uri {}", aspas_ps(self.metodo), aspas_ps(self.url));
        }
        let outros: Vec<_> = self.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("content-type")).collect();
        if !outros.is_empty() {
            v.push("$headers = @{".to_owned());
            v.extend(outros.iter().map(|(k, x)| format!("    {} = {}", aspas_ps(k), aspas_ps(x))));
            v.push("}".into());
            chamada += " -Headers $headers";
        }
        if !self.partes.is_empty() {
            v.push("$form = @{".into());
            v.extend(self.partes.iter().map(|(k, x, a)| format!("    {} = {}{}", aspas_ps(k), if *a { "Get-Item " } else { "" }, aspas_ps(x))));
            v.push("}".into());
            chamada += " -Form $form";
        } else {
            if let Some(t) = self.tipo {
                chamada += &format!(" -ContentType {}", aspas_ps(t));
            }
            if let Some(a) = &self.arquivo {
                chamada += &format!(" -InFile {}", aspas_ps(a));
            } else if let Some(c) = self.corpo {
                // O texto pronto não pode ter a marca de fim no começo de uma linha.
                v.push(if c.contains('\n') && !c.contains("\n'@") && !c.starts_with("'@") { format!("$body = @'\n{c}\n'@") } else { format!("$body = {}", aspas_ps(c)) });
                chamada += " -Body $body";
            }
        }
        if !self.conferir {
            chamada += " -SkipCertificateCheck";
        }
        if !self.seguir {
            chamada += " -MaximumRedirection 0";
        }
        if let Some(l) = self.limite {
            chamada += &format!(" -TimeoutSec {}", l.ceil());
        }
        v.push(chamada + " -SkipHttpErrorCheck");
        v.join("\n")
    }

    fn python(&self, httpx: bool) -> String {
        let lib = if httpx { "httpx" } else { "requests" };
        let mut v = vec![format!("import {lib}"), String::new()];
        let mut args = vec![aspas(self.metodo), aspas(self.url)];
        if !self.headers.is_empty() {
            v.push("headers = {".into());
            v.extend(self.headers.iter().map(|(k, x)| format!("    {}: {},", aspas(k), aspas(x))));
            v.push("}".into());
            args.push("headers=headers".into());
        }
        let chave = if httpx { "content" } else { "data" };
        if !self.partes.is_empty() {
            v.push("campos = [".into());
            v.extend(self.partes.iter().map(|(k, x, a)| format!("    ({}, {}),", aspas(k), if *a { format!("open({}, \"rb\")", aspas(x)) } else { format!("(None, {})", aspas(x)) })));
            v.push("]".into());
            args.push("files=campos".into());
        } else if let Some(a) = &self.arquivo {
            v.push(format!("corpo = open({}, \"rb\").read()", aspas(a)));
            args.push(format!("{chave}=corpo"));
        } else if let Some(c) = self.corpo {
            v.push(format!("corpo = {}", em_python(c)));
            args.push(format!("{chave}=corpo.encode()"));
        }
        if httpx {
            args.push(format!("follow_redirects={}", if self.seguir { "True" } else { "False" }));
        } else if !self.seguir {
            args.push("allow_redirects=False".into());
        }
        if !self.conferir {
            args.push("verify=False".into());
        }
        args.push(format!("timeout={}", self.limite.map_or("None".into(), segundos)));
        if v.last().is_some_and(|l| !l.is_empty()) {
            v.push(String::new());
        }
        v.push(format!("resposta = {lib}.request(\n    {},\n)", args.join(",\n    ")));
        v.push("print(resposta.status_code)\nprint(resposta.text)".into());
        v.join("\n")
    }

    fn headers_js(&self) -> Option<String> {
        (!self.headers.is_empty()).then(|| format!("  headers: {{\n{}\n  }},", self.headers.iter().map(|(k, x)| format!("    {}: {},", aspas(k), aspas(x))).collect::<Vec<_>>().join("\n")))
    }

    /// O formulário com arquivos, que o fetch e o axios montam igual.
    fn form_js(&self, v: &mut Vec<String>) {
        if self.partes.is_empty() {
            return;
        }
        v.push("const form = new FormData();".into());
        v.extend(self.partes.iter().map(|(k, x, a)| if *a { format!("form.append({}, await openAsBlob({}), {});", aspas(k), aspas(x), aspas(nome_do_arquivo(x))) } else { format!("form.append({}, {});", aspas(k), aspas(x)) }));
        v.push(String::new());
    }

    fn imports_js(&self, v: &mut Vec<String>) {
        if self.partes.iter().any(|p| p.2) {
            v.push("import { openAsBlob } from \"node:fs\";".into());
        } else if self.arquivo.is_some() {
            v.push("import { readFile } from \"node:fs/promises\";".into());
        }
    }

    fn fetch(&self) -> String {
        let mut v = Vec::new();
        if !self.conferir {
            v.push("// Certificado sem conferir: rode com NODE_TLS_REJECT_UNAUTHORIZED=0".into());
        }
        self.imports_js(&mut v);
        if !v.is_empty() {
            v.push(String::new());
        }
        self.form_js(&mut v);
        v.push(format!("const resposta = await fetch({}, {{", aspas(self.url)));
        v.push(format!("  method: {},", aspas(self.metodo)));
        v.extend(self.headers_js());
        if !self.partes.is_empty() {
            v.push("  body: form,".into());
        } else if let Some(a) = &self.arquivo {
            v.push(format!("  body: await readFile({}),", aspas(a)));
        } else if let Some(c) = self.corpo {
            let t = objeto_js(c).map_or_else(|| em_js(c), |o| format!("JSON.stringify({})", recuar(&o, 2)));
            // Texto solto ganha um Content-Type do fetch. Em bytes ele não inventa nenhum.
            v.push(if self.tipo.is_some() { format!("  body: {t},") } else { format!("  body: new TextEncoder().encode({t}),") });
        }
        if !self.seguir {
            v.push("  redirect: \"manual\",".into());
        }
        if let Some(l) = self.limite {
            v.push(format!("  signal: AbortSignal.timeout({:.0}),", l * 1000.));
        }
        v.push("});\n\nconsole.log(resposta.status);\nconsole.log(await resposta.text());".into());
        v.join("\n")
    }

    fn axios(&self) -> String {
        let mut v = vec!["import axios from \"axios\";".to_owned()];
        if !self.conferir {
            v.push("import { Agent } from \"node:https\";".into());
        }
        self.imports_js(&mut v);
        v.push(String::new());
        self.form_js(&mut v);
        v.push("const resposta = await axios({".into());
        v.push(format!("  method: {},", aspas(self.metodo)));
        v.push(format!("  url: {},", aspas(self.url)));
        match self.headers_js() {
            Some(h) if self.corpo.is_some() && self.tipo.is_none() => v.push(h.replacen('{', "{\n    \"Content-Type\": false,", 1)),
            None if self.corpo.is_some() => v.push("  headers: { \"Content-Type\": false },".into()),
            h => v.extend(h),
        }
        if !self.partes.is_empty() {
            v.push("  data: form,".into());
        } else if let Some(a) = &self.arquivo {
            v.push(format!("  data: await readFile({}),", aspas(a)));
        } else if let Some(c) = self.corpo {
            let json = self.tipo.is_some_and(|t| t.contains("json"));
            v.push(format!("  data: {},", objeto_js(c).filter(|_| json).map_or_else(|| em_js(c), |o| recuar(&o, 2))));
        }
        if !self.seguir {
            v.push("  maxRedirects: 0,".into());
        }
        if let Some(l) = self.limite {
            v.push(format!("  timeout: {:.0},", l * 1000.));
        }
        if !self.conferir {
            v.push("  httpsAgent: new Agent({ rejectUnauthorized: false }),".into());
        }
        v.push("  validateStatus: () => true,\n});\n\nconsole.log(resposta.status, resposta.data);".into());
        v.join("\n")
    }

    fn java(&self) -> String {
        let arquivos = self.arquivo.is_some() || self.partes.iter().any(|p| p.2);
        let mut v: Vec<String> = Vec::new();
        if !self.partes.is_empty() {
            v.push("import java.io.ByteArrayOutputStream;".into());
        }
        v.push("import java.net.URI;\nimport java.net.http.HttpClient;\nimport java.net.http.HttpRequest;\nimport java.net.http.HttpResponse;".into());
        if arquivos {
            v.push("import java.nio.file.Files;\nimport java.nio.file.Path;".into());
        }
        if self.limite.is_some() {
            v.push("import java.time.Duration;".into());
        }
        v.push("\npublic class Pedido {\n    public static void main(String[] args) throws Exception {".into());
        let mut b: Vec<String> = Vec::new();
        let publica = if !self.partes.is_empty() {
            b.push("var fronteira = \"----pedido\" + System.nanoTime();\nvar corpo = new ByteArrayOutputStream();".into());
            for (k, x, a) in self.partes {
                let nome = |t: &str| t.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
                let mut cabeca = format!("\r\nContent-Disposition: form-data; name=\"{}\"", nome(k));
                if *a {
                    cabeca += &format!("; filename=\"{}\"\r\nContent-Type: {}", nome(nome_do_arquivo(x)), super::envio::tipo_do_arquivo(x));
                }
                b.push(format!("corpo.write((\"--\" + fronteira + {}).getBytes(\"UTF-8\"));", aspas(&format!("{cabeca}\r\n\r\n{}", if *a { "" } else { x }))));
                if *a {
                    b.push(format!("corpo.write(Files.readAllBytes(Path.of({})));", aspas(x)));
                }
                b.push("corpo.write(\"\\r\\n\".getBytes(\"UTF-8\"));".into());
            }
            b.push("corpo.write((\"--\" + fronteira + \"--\\r\\n\").getBytes(\"UTF-8\"));\n".into());
            "HttpRequest.BodyPublishers.ofByteArray(corpo.toByteArray())".to_owned()
        } else if let Some(a) = &self.arquivo {
            format!("HttpRequest.BodyPublishers.ofFile(Path.of({}))", aspas(a))
        } else if let Some(c) = self.corpo {
            b.push(if em_bloco(c) { format!("var corpo = {};\n", BLOCO) } else { format!("var corpo = {};\n", aspas(c)) });
            "HttpRequest.BodyPublishers.ofString(corpo)".into()
        } else {
            "HttpRequest.BodyPublishers.noBody()".into()
        };
        b.push(format!("var cliente = HttpClient.newBuilder()\n    .followRedirects(HttpClient.Redirect.{})\n    .build();\n", if self.seguir { "NORMAL" } else { "NEVER" }));
        b.push(format!("var pedido = HttpRequest.newBuilder(URI.create({}))", aspas(self.url)));
        // Estes o HttpClient monta sozinho e recusa receber.
        b.extend(self.headers.iter().filter(|(k, _)| !["host", "content-length", "connection", "expect", "upgrade"].contains(&k.to_lowercase().as_str())).map(|(k, x)| format!("    .header({}, {})", aspas(k), aspas(x))));
        if !self.partes.is_empty() {
            b.push("    .header(\"Content-Type\", \"multipart/form-data; boundary=\" + fronteira)".into());
        }
        if let Some(l) = self.limite {
            b.push(format!("    .timeout(Duration.ofMillis({:.0}))", l * 1000.));
        }
        b.push(format!("    .method({}, {publica})\n    .build();\n", aspas(self.metodo)));
        b.push("var resposta = cliente.send(pedido, HttpResponse.BodyHandlers.ofString());\nSystem.out.println(resposta.statusCode());\nSystem.out.println(resposta.body());".into());
        v.push(format!("        {}\n    }}\n}}", recuar(&b.join("\n"), 8).replace("\n        \n", "\n\n")));
        let t = v.join("\n");
        match self.corpo {
            // O bloco fica na margem: o Java tira o recuo comum e o espaço do fim das linhas.
            Some(c) if t.contains(BLOCO) => {
                let linhas: Vec<String> = c.replace('\\', "\\\\").replace("\"\"\"", "\\\"\\\"\\\"").split('\n').map(|l| if let Some(l) = l.strip_suffix(' ') { format!("{l}\\s") } else if let Some(l) = l.strip_suffix('\t') { format!("{l}\\t") } else { l.to_owned() }).collect();
                t.replacen(BLOCO, &format!("\"\"\"\n{}\\\n\"\"\"", linhas.join("\n")), 1)
            }
            _ => t,
        }
    }

    fn csharp(&self) -> String {
        let mut v = vec!["using System.Net.Http.Headers;\nusing System.Text;\n".to_owned()];
        let mut ajustes = Vec::new();
        if !self.seguir {
            ajustes.push("    AllowAutoRedirect = false,");
        }
        if !self.conferir {
            ajustes.push("    ServerCertificateCustomValidationCallback = HttpClientHandler.DangerousAcceptAnyServerCertificateValidator,");
        }
        if ajustes.is_empty() {
            v.push("using var cliente = new HttpClient();".into());
        } else {
            v.push(format!("using var cliente = new HttpClient(new HttpClientHandler\n{{\n{}\n}});", ajustes.join("\n")));
        }
        if let Some(l) = self.limite {
            v.push(format!("cliente.Timeout = TimeSpan.FromMilliseconds({:.0});", l * 1000.));
        }
        v.push(format!("var pedido = new HttpRequestMessage(new HttpMethod({}), {});", aspas(self.metodo), aspas(self.url)));
        v.extend(self.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("content-type")).map(|(k, x)| format!("pedido.Headers.TryAddWithoutValidation({}, {});", aspas(k), aspas(x))));
        if !self.partes.is_empty() {
            v.push("\nvar corpo = new MultipartFormDataContent();".into());
            v.extend(self.partes.iter().map(|(k, x, a)| {
                if *a { format!("corpo.Add(new ByteArrayContent(File.ReadAllBytes({})), {}, {});", aspas(x), aspas(&k.replace('"', "%22")), aspas(&nome_do_arquivo(x).replace('"', "%22"))) } else { format!("corpo.Add(new StringContent({}), {});", aspas(x), aspas(&k.replace('"', "%22"))) }
            }));
            v.push("pedido.Content = corpo;".into());
        } else {
            if let Some(a) = &self.arquivo {
                v.push(format!("pedido.Content = new ByteArrayContent(File.ReadAllBytes({}));", aspas(a)));
            } else if let Some(c) = self.corpo {
                let texto = if em_bloco(c) { format!("@\"{}\"", c.replace('"', "\"\"")) } else { aspas(c) };
                v.push(format!("pedido.Content = new ByteArrayContent(Encoding.UTF8.GetBytes({texto}));"));
            }
            if let Some(t) = self.tipo.filter(|_| self.com_corpo()) {
                v.push(format!("pedido.Content.Headers.ContentType = MediaTypeHeaderValue.Parse({});", aspas(t)));
            }
        }
        v.push("\nvar resposta = await cliente.SendAsync(pedido);\nConsole.WriteLine((int)resposta.StatusCode);\nConsole.WriteLine(await resposta.Content.ReadAsStringAsync());".into());
        v.join("\n")
    }

    fn go(&self) -> String {
        let arquivos = self.arquivo.is_some() || self.partes.iter().any(|p| p.2);
        let mut usa = vec!["fmt", "io", "net/http"];
        let mut b: Vec<String> = Vec::new();
        let corpo = if !self.partes.is_empty() {
            usa.extend(["bytes", "mime/multipart"]);
            b.push("corpo := &bytes.Buffer{}\nform := multipart.NewWriter(corpo)".into());
            for (n, (k, x, a)) in self.partes.iter().enumerate() {
                b.push(if *a { format!("arquivo{n}, erro := os.ReadFile({})\nif erro != nil {{\n\tpanic(erro)\n}}\nparte{n}, _ := form.CreateFormFile({}, {})\nparte{n}.Write(arquivo{n})", aspas(x), aspas(k), aspas(nome_do_arquivo(x))) } else { format!("form.WriteField({}, {})", aspas(k), aspas(x)) });
            }
            b.push("form.Close()\n".into());
            "corpo"
        } else if let Some(a) = &self.arquivo {
            b.push(format!("corpo, erro := os.Open({})\nif erro != nil {{\n\tpanic(erro)\n}}\ndefer corpo.Close()\n", aspas(a)));
            "corpo"
        } else if let Some(c) = self.corpo {
            usa.push("strings");
            b.push(format!("corpo := strings.NewReader({})\n", if em_bloco(c) && !c.contains('`') { BLOCO.to_owned() } else { aspas(c) }));
            "corpo"
        } else {
            "nil"
        };
        if arquivos {
            usa.push("os");
        }
        b.push(format!("pedido, erro := http.NewRequest({}, {}, {corpo})\nif erro != nil {{\n\tpanic(erro)\n}}", aspas(self.metodo), aspas(self.url)));
        b.extend(self.headers.iter().map(|(k, x)| if k.eq_ignore_ascii_case("host") { format!("pedido.Host = {}", aspas(x)) } else { format!("pedido.Header.Set({}, {})", aspas(k), aspas(x)) }));
        if !self.partes.is_empty() {
            b.push("pedido.Header.Set(\"Content-Type\", form.FormDataContentType())".into());
        }
        let mut c = Vec::new();
        if let Some(l) = self.limite {
            usa.push("time");
            c.push(format!("\tTimeout: {:.0} * time.Millisecond,", l * 1000.));
        }
        if !self.seguir {
            c.push("\tCheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },".into());
        }
        if !self.conferir {
            usa.push("crypto/tls");
            c.push("\tTransport: &http.Transport{TLSClientConfig: &tls.Config{InsecureSkipVerify: true}},".into());
        }
        b.push(if c.is_empty() { "\ncliente := &http.Client{}".into() } else { format!("\ncliente := &http.Client{{\n{}\n}}", c.join("\n")) });
        b.push("resposta, erro := cliente.Do(pedido)\nif erro != nil {\n\tpanic(erro)\n}\ndefer resposta.Body.Close()\n\ndados, _ := io.ReadAll(resposta.Body)\nfmt.Println(resposta.StatusCode)\nfmt.Println(string(dados))".into());
        usa.sort();
        let t = format!("package main\n\nimport (\n{}\n)\n\nfunc main() {{\n\t{}\n}}", usa.iter().map(|u| format!("\t\"{u}\"")).collect::<Vec<_>>().join("\n"), b.join("\n").replace('\n', "\n\t").replace("\n\t\n", "\n\n"));
        match self.corpo {
            Some(c) if t.contains(BLOCO) => t.replacen(BLOCO, &format!("`{c}`"), 1),
            _ => t,
        }
    }

    fn cru(&self) -> String {
        let (host, resto) = match self.url.split_once("://") {
            Some((_, r)) => {
                let i = r.find(['/', '?', '#']).unwrap_or(r.len());
                (r[..i].to_owned(), r[i..].split('#').next().unwrap_or_default().to_owned())
            }
            None => {
                let i = self.url.find('/').unwrap_or(self.url.len());
                (self.url[..i].to_owned(), self.url[i..].to_owned())
            }
        };
        let mut v = vec![format!("{} {}{resto} HTTP/1.1", self.metodo, if resto.starts_with('/') { "" } else { "/" })];
        if !self.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
            v.push(format!("Host: {}", host.rsplit('@').next().unwrap_or(&host)));
        }
        v.extend(self.headers.iter().map(|(k, x)| format!("{k}: {x}")));
        let mut fim = String::new();
        if !self.partes.is_empty() {
            v.push("Content-Type: multipart/form-data; boundary=fronteira".into());
            for (k, x, a) in self.partes {
                fim += &if *a { format!("--fronteira\nContent-Disposition: form-data; name=\"{k}\"; filename=\"{}\"\n\n< {x}\n", nome_do_arquivo(x)) } else { format!("--fronteira\nContent-Disposition: form-data; name=\"{k}\"\n\n{x}\n") };
            }
            fim += "--fronteira--";
        } else if let Some(a) = &self.arquivo {
            fim = format!("< {a}");
        } else if let Some(c) = self.corpo {
            fim = c.into();
        }
        if !fim.is_empty() {
            v.push(String::new());
            v.push(fim);
        }
        v.join("\n")
    }
}

/// Guarda o lugar do corpo até o recuo terminar, porque dentro dele nada pode andar.
const BLOCO: &str = "\u{1}corpo\u{1}";

#[cfg(test)]
mod testes {
    use super::*;
    use crate::nucleo::{
        curl,
        envio::{Contexto, preparar},
        modelo::{Arvore, Corpo, Linha, Modo, Request},
        variaveis::juntar,
    };
    use std::collections::BTreeMap;

    fn pronto(r: &Request) -> Preparado {
        let v = juntar(&Arvore::default(), &[], &[("token".into(), "abc".into())]);
        preparar(r, &Contexto { raiz: Path::new("/tmp"), linhagem: &[], variaveis: &v, segredos: &BTreeMap::default(), certificados: Default::default(), cookies: Default::default(), proxy: Default::default(), esconder: true })
    }

    /// O curl gerado, lido de volta, dá o mesmo pedido, no bash e no Windows.
    #[test]
    fn curl_vai_e_volta() {
        let estranho = "{\n  \"a\": \"it's \\\"x\\\" 100% %PATH% ^ & | < > ! `b` $HOME \\\\ ç 😀\"\n}";
        for corpo in [estranho, "a=1", "[1]", "@arquivo", "x\n\ny  \n"] {
            let mut r = Request::novo("PUT", "http://a.b/c?x=1&y={z}[2]");
            r.separar_query();
            r.headers = vec![Linha::nova("Content-Type", "text/plain; charset=\"utf-8\""), Linha::nova("Vazio", ""), Linha::nova("X", "a%20b 50% \\")];
            r.corpo = Corpo::novo(Modo::Texto, corpo);
            r.ajustes.conferir = false;
            let p = pronto(&r);
            for l in [Linguagem::Curl, Linguagem::CurlCmd] {
                let t = gerar(l, &p);
                let volta = pronto(&curl::ler(&t).unwrap().request);
                assert_eq!((&volta.pedido.metodo, &volta.pedido.url, &volta.pedido.headers, &volta.corpo), (&p.pedido.metodo, &p.pedido.url, &p.pedido.headers, &p.corpo), "{t}");
                assert_eq!((volta.pedido.conferir, volta.pedido.seguir), (false, p.pedido.seguir));
            }
        }
    }

    #[test]
    fn o_js_nao_muda_numero() {
        assert!(objeto_js("{\"a\":[1,2.5,\"x\"]}").is_some());
        for t in ["{\"a\":12345678901234567890}", "{\"a\":1.0}", "{\"a\":1,\"a\":2}", "{\"__proto__\":1}", "{\"a\":{{x}}}", "1", "{\"a\":1e30}"] {
            assert!(objeto_js(t).is_none(), "{t}");
        }
    }
}
