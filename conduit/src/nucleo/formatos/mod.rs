//! De e para as outras ferramentas. O formato é descoberto pelo conteúdo, e não pelo nome do
//! arquivo: `.json` serve a quase todos.
//!
//! O que não dá para trazer vira aviso, com o nome de onde ficou.
mod bruno;
mod har;
mod insomnia;
mod openapi;
mod postman;

use super::{
    json::Json,
    modelo::{Ambiente, Arvore, Auth, Conta, Conteudo, Corpo, Linha, Modo, No, Regra, Request, TipoDeAuth},
    yaml,
};
use base::texto::plural;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Formato {
    Postman,
    Insomnia,
    Bruno,
    OpenApi,
    Har,
}

impl Formato {
    /// Os que também sei escrever.
    pub const SAIDA: [Self; 4] = [Self::Postman, Self::Insomnia, Self::Bruno, Self::OpenApi];

    pub fn nome(self) -> &'static str {
        match self {
            Self::Postman => "Postman",
            Self::Insomnia => "Insomnia",
            Self::Bruno => "Bruno",
            Self::OpenApi => "OpenAPI",
            Self::Har => "HAR do navegador",
        }
    }
    /// O que sai, para a tela de exportar.
    pub fn descricao(self) -> &'static str {
        match self {
            Self::Postman => "Um arquivo por collection, com os ambientes ao lado",
            Self::Insomnia => "Um arquivo só, com collections e ambientes",
            Self::Bruno => "Uma pasta com um arquivo por request, boa para o git",
            Self::OpenApi => "Uma descrição aproximada da API, em JSON ou YAML",
            Self::Har => "",
        }
    }
}

/// O que veio de um arquivo, antes de entrar no workspace.
#[derive(Debug)]
pub struct Trazido {
    pub formato: Formato,
    pub collections: Vec<No>,
    pub ambientes: Vec<Ambiente>,
    pub avisos: Vec<String>,
}

impl Trazido {
    fn novo(formato: Formato) -> Self {
        Self { formato, collections: Vec::new(), ambientes: Vec::new(), avisos: Vec::new() }
    }

    pub fn resumo(&self) -> String {
        fn pastas(v: &[No]) -> usize {
            v.iter().filter(|n| !n.e_request()).map(|n| 1 + pastas(n.itens())).sum()
        }
        let p: usize = self.collections.iter().map(|c| pastas(c.itens())).sum();
        let r: usize = self.collections.iter().map(No::quantos).sum();
        [(self.collections.len(), "collection", "collections"), (p, "pasta", "pastas"), (r, "request", "requests"), (self.ambientes.len(), "ambiente", "ambientes")]
            .into_iter()
            .filter(|(n, ..)| *n > 0)
            .map(|(n, um, varios)| plural(n, um, varios))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Junta avisos iguais de vários requests numa linha só.
#[derive(Default)]
struct Avisos(Vec<(String, Vec<String>)>);

impl Avisos {
    fn por(&mut self, motivo: &str, onde: &str) {
        match self.0.iter_mut().find(|(m, _)| m == motivo) {
            Some((_, v)) => {
                if !onde.is_empty() && !v.iter().any(|o| o == onde) {
                    v.push(onde.into());
                }
            }
            None => self.0.push((motivo.into(), Some(onde.to_owned()).filter(|o| !o.is_empty()).into_iter().collect())),
        }
    }
    fn prontos(self) -> Vec<String> {
        self.0
            .into_iter()
            .map(|(m, v)| match v.len() {
                0 => m,
                1..=3 => format!("{m}: {}", v.join(", ")),
                n => format!("{m}: {} e mais {}", v[..2].join(", "), n - 2),
            })
            .collect()
    }
}

fn ler_texto(p: &Path) -> Result<String, String> {
    let b = fs::read(p).map_err(|e| format!("Não consegui ler o arquivo: {e}"))?;
    let t = super::http::texto(&b, "");
    Ok(t.trim_start_matches('\u{feff}').to_owned())
}

fn ler_valor(t: &str) -> Result<Value, String> {
    if t.trim_start().starts_with(['{', '[']) {
        return serde_json::from_str(t).map_err(|e| format!("O JSON está quebrado na linha {}.", e.line()));
    }
    yaml::ler(t).map_err(|e| format!("O YAML está quebrado na linha {}: {}.", e.linha, e.motivo))
}

/// Qual formato é, olhando o conteúdo.
fn reconhecer(v: &Value) -> Option<Formato> {
    let m = v.as_object()?;
    let t = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or_default();
    if m.contains_key("openapi") || m.contains_key("swagger") {
        return Some(Formato::OpenApi);
    }
    if t("_type") == "export" || m.contains_key("__export_format") || t("type").contains("insomnia.rest/") {
        return Some(Formato::Insomnia);
    }
    if v["log"]["entries"].is_array() {
        return Some(Formato::Har);
    }
    let postman = v["info"]["schema"].as_str().is_some_and(|s| s.contains("collection/v2")) || (m.contains_key("info") && m.contains_key("item")) || (m.contains_key("values") && m.contains_key("_postman_variable_scope")) || (m.contains_key("values") && m.contains_key("name")) || v["collection"]["item"].is_array();
    postman.then_some(Formato::Postman)
}

/// Lê um arquivo ou uma pasta.
pub fn importar(p: &Path) -> Result<Trazido, String> {
    if !p.exists() {
        return Err(format!("Não achei {}.", p.display()));
    }
    if p.is_dir() {
        return bruno::importar_pasta(p);
    }
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bru")) {
        return bruno::importar_arquivo(p);
    }
    let nome = p.file_name().unwrap_or_default().to_string_lossy();
    let nome = nome.split('.').next().unwrap_or_default().to_owned();
    importar_texto(&ler_texto(p)?, if nome.is_empty() { "Importada" } else { &nome })
}

/// Lê o conteúdo de um arquivo, com um nome para quando ele não diz o seu.
pub fn importar_texto(t: &str, nome: &str) -> Result<Trazido, String> {
    let v = ler_valor(t)?;
    let ruim = "Não reconheci o formato. Entendo Postman, Insomnia, Bruno, OpenAPI, Swagger e HAR.";
    let z = match reconhecer(&v).ok_or(ruim)? {
        Formato::Postman => postman::importar(&v, nome),
        Formato::Insomnia => insomnia::importar(&v, nome),
        Formato::OpenApi => openapi::importar(&v, nome),
        Formato::Har => har::importar(&v, nome),
        Formato::Bruno => return Err(ruim.into()),
    }?;
    if z.collections.is_empty() && z.ambientes.is_empty() {
        return Err(format!("O arquivo é do {}, mas não tem nenhuma collection nem ambiente.", z.formato.nome()));
    }
    Ok(z)
}

/// O que entrou no workspace.
#[derive(Debug, Default, PartialEq)]
pub struct Entrou {
    pub collections: Vec<String>,
    pub ambientes: Vec<String>,
    /// Os que ganharam número por já existir um com o nome.
    pub renomeados: usize,
}

pub fn aplicar(a: &mut Arvore, z: Trazido) -> Entrou {
    let mut e = Entrou::default();
    let livre = |nome: &str, usados: &mut BTreeSet<String>, reserva: &str| {
        let base = if nome.trim().is_empty() { reserva } else { nome.trim() };
        let nome = if usados.contains(base) { (2..).map(|n| format!("{base} {n}")).find(|n| !usados.contains(n)).unwrap() } else { base.to_owned() };
        usados.insert(nome.clone());
        (nome.clone(), nome != base)
    };
    let mut usados: BTreeSet<String> = a.collections.iter().map(|c| c.nome.clone()).collect();
    for mut c in z.collections {
        let (nome, mudou) = livre(&c.nome, &mut usados, "Importada");
        c.nome = nome;
        e.renomeados += mudou as usize;
        e.collections.push(c.id.clone());
        a.collections.push(c);
    }
    let mut usados: BTreeSet<String> = a.ambientes.iter().map(|c| c.nome.clone()).collect();
    for mut x in z.ambientes {
        let (nome, mudou) = livre(&x.nome, &mut usados, "Ambiente");
        x.nome = nome;
        e.renomeados += mudou as usize;
        e.ambientes.push(x.id.clone());
        a.ambientes.push(x);
    }
    e
}

/// Escreve as collections escolhidas. Devolve o que ficou de fora.
pub fn exportar(collections: &[&No], ambientes: &[Ambiente], formato: Formato, destino: &Path, com_segredo: bool) -> Result<Vec<String>, String> {
    let mut avisos = Avisos::default();
    let c: Vec<No> = collections.iter().map(|n| sem_credencial((*n).clone(), com_segredo, &mut avisos)).collect();
    let mut a = ambientes.to_vec();
    if !com_segredo {
        for x in &mut a {
            esvaziar(&mut x.valores);
        }
    }
    let r = match formato {
        Formato::Postman => postman::exportar(&c, &a, destino, &mut avisos),
        Formato::Insomnia => insomnia::exportar(&c, &a, destino, &mut avisos),
        Formato::Bruno => bruno::exportar(&c, &a, destino, &mut avisos),
        Formato::OpenApi => openapi::exportar(&c, &a, destino, &mut avisos),
        Formato::Har => return Err("Não sei escrever HAR.".into()),
    };
    r.map_err(|e| format!("Não consegui gravar: {e}"))?;
    Ok(avisos.prontos())
}

fn esvaziar(v: &mut [Linha]) {
    for l in v.iter_mut().filter(|l| l.secreta) {
        l.valor.clear();
    }
}

/// Tira o valor das variáveis secretas e o que estiver escrito direto na autenticação.
fn sem_credencial(mut n: No, com_segredo: bool, avisos: &mut Avisos) -> No {
    if com_segredo {
        return n;
    }
    let nome = n.nome.clone();
    let mut limpar = |a: &mut Auth| {
        let campos: &[&str] = match a.tipo() {
            TipoDeAuth::Bearer => &["token"],
            TipoDeAuth::Basic => &["password"],
            TipoDeAuth::Chave => &["value"],
            TipoDeAuth::OAuth2 => &["clientSecret", "password"],
            _ => &[],
        };
        for c in campos {
            let v = a.campo(c);
            if !v.is_empty() && !v.contains("{{") {
                a.por(c, "");
                avisos.por("Credencial escrita direto ficou de fora", &nome);
            }
        }
    };
    match &mut n.conteudo {
        Conteudo::Request(r) => limpar(&mut r.auth),
        Conteudo::Grupo(g) => {
            limpar(&mut g.auth);
            esvaziar(&mut g.variaveis);
            g.itens = std::mem::take(&mut g.itens).into_iter().map(|f| sem_credencial(f, false, avisos)).collect();
        }
    }
    n
}

fn gravar(p: &Path, t: &str) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    base::dados::gravar_bytes(p, t.as_bytes()).map_err(std::io::Error::other)
}

/// Um nome de arquivo livre dentro da pasta.
fn arquivo_livre(nome: &str, usados: &mut BTreeSet<String>) -> String {
    let base = Some(super::disco::slug(nome)).filter(|s| !s.is_empty()).unwrap_or_else(|| "item".into());
    let livre = if usados.contains(&base) { (2..).map(|n| format!("{base}-{n}")).find(|n| !usados.contains(n)).unwrap() } else { base };
    usados.insert(livre.clone());
    livre
}

fn txt(v: &Value) -> String {
    yaml::texto_de(v)
}

/// Uma linha de uma lista `[{key, value, disabled}]`.
fn linhas_de(v: &Value, chave: &str) -> Vec<Linha> {
    v.as_array().into_iter().flatten().filter(|i| !txt(&i[chave]).is_empty()).map(|i| Linha::nova(txt(&i[chave]), txt(&i["value"])).desligada(i["disabled"] == true)).collect()
}

/// O `:id` do caminho vira variável. O valor que veio junto vai para a lista de variáveis da
/// collection, e quando outro request usa o mesmo nome com outro valor, o valor entra direto.
fn variaveis_do_caminho(url: &str, valores: &[(String, String)], vars: &mut Vec<Linha>) -> String {
    static PEDACO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/:([A-Za-z_][\w-]*)").unwrap());
    let (base, resto) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
    let novo = PEDACO.replace_all(base, |c: &regex::Captures| {
        let nome = &c[1];
        let valor = valores.iter().find(|(k, _)| k == nome).map(|(_, v)| v.as_str()).unwrap_or_default();
        match vars.iter_mut().find(|l| l.chave == *nome) {
            Some(l) if l.valor.is_empty() => l.valor = valor.into(),
            Some(l) if !valor.is_empty() && l.valor != valor => return format!("/{valor}"),
            Some(_) => {}
            None => vars.push(Linha::nova(nome, valor)),
        }
        if valor == format!("{{{{{nome}}}}}") { format!("/{valor}") } else { format!("/{{{{{nome}}}}}") }
    });
    format!("{novo}{resto}")
}

fn cara_de_json(t: &str) -> bool {
    t.trim_start().starts_with(['{', '['])
}

fn arrumado(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

/// O caminho de um valor da resposta, sem confundir um campo chamado `status` com o status.
fn onde_do_json(caminho: &str) -> String {
    let c = caminho.trim_start_matches('.');
    let primeiro = c.split(['.', '[']).next().unwrap_or_default();
    if ["status", "tempo", "tamanho", "corpo", "header", "cookie"].contains(&primeiro.to_lowercase().as_str()) { format!("[\"{primeiro}\"]{}", &c[primeiro.len()..]) } else { c.to_owned() }
}

/// O contrário, com o nome do campo de volta ao natural.
fn json_do_onde(onde: &str) -> String {
    match onde.strip_prefix("[\"").and_then(|r| r.split_once("\"]")) {
        Some((n, resto)) if n.chars().all(|c| c.is_alphanumeric() || c == '_') => format!("{n}{resto}"),
        _ => onde.to_owned(),
    }
}

/// As expressões que reconhecem um script. Montar todas custa caro, então é uma vez só.
struct Scripts {
    comentario: Regex,
    guarda_json: Regex,
    json: Regex,
    guardar: Regex,
    status: Regex,
    header: Regex,
    contas: Vec<(Regex, Conta)>,
    existe: Regex,
    embrulho: Regex,
}

static SCRIPTS: LazyLock<Scripts> = LazyLock::new(|| {
    const TXT: &str = r#"(?:"[^"\\]*"|'[^'\\]*')"#;
    const PM: &str = "(?:pm|insomnia)";
    let campo = r#"(?:\.[A-Za-z_$][\w$]*|\[\d+\]|\["[^"]+"\]|\['[^']+'\])+"#;
    let valor = format!(r"JSONRESP{campo}|{PM}\.response\.headers\.get\(\s*{TXT}\s*\)|{PM}\.cookies\.get\(\s*{TXT}\s*\)|{PM}\.response\.(?:code|status|responseTime|text\(\)|size\(\)\.body)|responseBody|responseCode\.code|responseTime");
    // As classes do Unicode deixam a montagem centenas de vezes mais lenta, e aqui é só código.
    let re = |t: &str| Regex::new(&t.replace("VALOR", &valor).replace("TXT", TXT).replace("PM", PM).replace(r"[\w$]", "[0-9A-Za-z_$]").replace(r"\w", "[0-9A-Za-z_]").replace(r"[\s\S]", "(?s:.)").replace(r"\s", "[ \t\r\n]").replace(r"\d", "[0-9]")).unwrap();
    let conta = |nome: &str| re(&format!(r"PM\.expect\(\s*(VALOR)\s*\)\.to\.{nome}\(\s*(TXT|-?\d+(?:\.\d+)?|true|false|null)\s*\)\s*;?"));
    Scripts {
        comentario: re(r"(?m)^\s*//.*$|/\*[\s\S]*?\*/"),
        guarda_json: re(r"(?:var|let|const)\s+(\w+)\s*=\s*(?:PM\.response\.json\(\)|JSON\.parse\((?:responseBody|PM\.response\.text\(\))\))\s*;?"),
        json: re(r"PM\.response\.json\(\)"),
        guardar: re(r"(?:PM\.(?:environment|collectionVariables|globals|variables|baseEnvironment)\.set|postman\.set(?:Environment|Global)Variable)\(\s*(TXT)\s*,\s*(VALOR)\s*\)\s*;?"),
        status: re(r"PM\.response\.to\.have\.status\((\d+)\)\s*;?"),
        header: re(r"PM\.response\.to\.have\.header\((TXT)\)\s*;?"),
        contas: vec![
            (conta(r"(?:eql?|equals?|be\.equal|be\.eql)"), Conta::Igual),
            (conta(r"not\.(?:eql?|equals?|be\.equal|be\.eql)"), Conta::Diferente),
            (conta("(?:include|contain)"), Conta::Contem),
            (conta(r"be\.(?:above|greaterThan)"), Conta::Maior),
            (conta(r"be\.(?:below|lessThan)"), Conta::Menor),
        ],
        existe: re(r"PM\.expect\(\s*(VALOR)\s*\)\.to\.(?:exist|be\.ok|not\.be\.undefined)\s*;?"),
        // O título pode ter aspas escapadas.
        embrulho: re(r#"PM\.test\(\s*(?:"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`[^`]*`)\s*,\s*(?:async\s*)?(?:function\s*\(\s*\)|\(\s*\)\s*=>)\s*\{?"#),
    }
});

/// Traduz o script de teste do Postman e do Insomnia no que cabe em regra: guardar valor da
/// resposta e conferir status, tempo, header e campo. Diz se sobrou alguma coisa sem traduzir.
fn regras_do_script(script: &str) -> (Vec<Regra>, bool) {
    if script.trim().is_empty() {
        return (Vec::new(), false);
    }
    let x = &*SCRIPTS;
    let sem_aspas = |t: &str| t.trim().trim_matches(['"', '\'']).to_owned();
    let onde = |v: &str| -> String {
        let entre = || sem_aspas(v.split_once('(').map(|(_, r)| r.trim_end_matches(')')).unwrap_or_default());
        match v.strip_prefix("JSONRESP") {
            Some(c) => onde_do_json(&c.replace("['", "[\"").replace("']", "\"]")),
            None if v.contains("headers.get") => format!("header.{}", entre()),
            None if v.contains("cookies.get") => format!("cookie.{}", entre()),
            None if v.ends_with("esponseTime") => "tempo".into(),
            None if v.contains("size()") => "tamanho".into(),
            None if v.contains("text()") || v == "responseBody" => "corpo".into(),
            None => "status".into(),
        }
    };

    let mut t = x.comentario.replace_all(script, "").into_owned();
    // A variável que guarda o JSON da resposta vira um nome só.
    let nomes: Vec<String> = x.guarda_json.captures_iter(&t).map(|c| c[1].to_owned()).collect();
    t = x.guarda_json.replace_all(&t, "").into_owned();
    for n in &nomes {
        t = Regex::new(&format!(r"\b{n}\b(\s*[.\[])")).unwrap().replace_all(&t, "JSONRESP$1").into_owned();
    }
    t = x.json.replace_all(&t, "JSONRESP").into_owned();

    let mut achadas: Vec<(usize, usize, Regra)> = Vec::new();
    let mut usar = |r: &Regex, f: &dyn Fn(&regex::Captures) -> (String, Conta, String)| {
        for c in r.captures_iter(&t) {
            let m = c.get(0).unwrap();
            let (onde, conta, alvo) = f(&c);
            achadas.push((m.start(), m.end(), Regra { onde, conta, alvo }));
        }
    };
    usar(&x.guardar, &|c| (onde(&c[2]), Conta::Guardar, sem_aspas(&c[1])));
    usar(&x.status, &|c| ("status".into(), Conta::Igual, c[1].into()));
    usar(&x.header, &|c| (format!("header.{}", sem_aspas(&c[1])), Conta::Existe, String::new()));
    for (r, conta) in &x.contas {
        usar(r, &|c| (onde(&c[1]), *conta, sem_aspas(&c[2])));
    }
    usar(&x.existe, &|c| (onde(&c[1]), Conta::Existe, String::new()));
    achadas.sort_by_key(|(a, ..)| *a);
    let (mut resto, mut de) = (String::new(), 0);
    for (a, b, _) in &achadas {
        resto.push_str(&t[de..*a]);
        de = *b;
    }
    resto.push_str(&t[de..]);
    // O que embrulha os testes não é código que se perde.
    let resto = x.embrulho.replace_all(&resto, "");
    let sobrou = resto.chars().any(|c| !c.is_whitespace() && !"});".contains(c));
    (achadas.into_iter().map(|(.., r)| r).collect(), sobrou)
}

/// As regras como script de teste, que o Postman e o Insomnia rodam.
fn script_das_regras(regras: &[Regra], prefixo: &str) -> Vec<String> {
    let q = |t: &str| Value::from(t).to_string();
    let mut v = Vec::new();
    let mut json = false;
    let mut linhas = Vec::new();
    for r in regras.iter().filter(|r| !r.onde.trim().is_empty()) {
        let onde = r.onde.trim();
        let baixo = onde.to_lowercase();
        let valor = match baixo.as_str() {
            "status" => format!("{prefixo}.response.code"),
            "tempo" => format!("{prefixo}.response.responseTime"),
            "tamanho" => format!("{prefixo}.response.size().body"),
            "corpo" => format!("{prefixo}.response.text()"),
            b if b.starts_with("header.") => format!("{prefixo}.response.headers.get({})", q(&onde[7..])),
            b if b.starts_with("cookie.") => format!("{prefixo}.cookies.get({})", q(&onde[7..])),
            _ => {
                json = true;
                let o = json_do_onde(onde);
                format!("json{}{o}", if o.starts_with('[') { "" } else { "." })
            }
        };
        let alvo = || if r.alvo.parse::<f64>().is_ok() || ["true", "false", "null"].contains(&r.alvo.as_str()) { r.alvo.clone() } else { q(&r.alvo) };
        let teste = |t: String| format!("{prefixo}.test({}, () => {t});", q(&format!("{onde} {} {}", r.conta.nome(), r.alvo).trim().to_owned()));
        linhas.push(match r.conta {
            Conta::Guardar => format!("{prefixo}.environment.set({}, {valor});", q(&r.alvo)),
            Conta::Igual if baixo == "status" => teste(format!("{prefixo}.response.to.have.status({})", alvo())),
            Conta::Igual => teste(format!("{prefixo}.expect({valor}).to.eql({})", alvo())),
            Conta::Diferente => teste(format!("{prefixo}.expect({valor}).to.not.eql({})", alvo())),
            Conta::Contem => teste(format!("{prefixo}.expect({valor}).to.include({})", q(&r.alvo))),
            Conta::Maior => teste(format!("{prefixo}.expect({valor}).to.be.above({})", alvo())),
            Conta::Menor => teste(format!("{prefixo}.expect({valor}).to.be.below({})", alvo())),
            Conta::Existe => teste(format!("{prefixo}.expect({valor}).to.exist")),
        });
    }
    if json {
        v.push(format!("const json = {prefixo}.response.json();"));
    }
    v.extend(linhas);
    v
}

/// O texto de um GraphQL separado em consulta e variáveis.
fn graphql(consulta: &Value, variaveis: &Value) -> Corpo {
    let v = match variaveis {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => arrumado(v),
    };
    Corpo { variaveis: if v.trim() == "{}" { String::new() } else { v }, ..Corpo::novo(Modo::GraphQl, txt(consulta)) }
}

/// As variáveis do GraphQL como valor, quando são JSON de verdade.
fn variaveis_do_graphql(c: &Corpo) -> Value {
    if Json::ler(&*c.variaveis).is_ok() { serde_json::from_str(&c.variaveis).unwrap_or(Value::Null) } else { Value::Null }
}

/// Um header que valia para a pasta inteira vai para cada request que não tem o seu.
fn espalhar_headers(n: &mut No, h: &[Linha]) {
    match &mut n.conteudo {
        Conteudo::Request(r) => {
            let faltam: Vec<Linha> = h.iter().filter(|h| !r.headers.iter().any(|x| x.chave.eq_ignore_ascii_case(&h.chave))).cloned().collect();
            r.headers.extend(faltam);
        }
        Conteudo::Grupo(g) => g.itens.iter_mut().for_each(|f| espalhar_headers(f, h)),
    }
}

/// O exemplo de resposta como o Conduit guarda.
fn exemplo(nome: &str, status: u64, motivo: &str, headers: Vec<(String, String)>, corpo: String, pedido: (&str, &str)) -> Value {
    json!({
        "id": format!("ex-{}", super::modelo::sorteio(3)), "name": nome, "savedAt": chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "status": status, "reason": motivo, "ok": true, "error": "", "elapsedMs": null, "sizeBytes": corpo.len(),
        "request": {"method": pedido.0, "url": pedido.1, "headers": [], "body": ""},
        "response": {"headers": headers.into_iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(), "body": corpo},
    })
}

fn com_extensao(p: &Path, fim: &str) -> PathBuf {
    if p.extension().is_some() { p.to_owned() } else { p.with_extension(fim) }
}

#[cfg(test)]
mod testes;
