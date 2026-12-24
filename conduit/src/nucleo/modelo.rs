//! O que um workspace guarda: ambientes, collections, pastas e requests.
use super::yaml::{Mapa, texto_de, verdade};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

/// Id curto e estável para um item novo.
pub fn novo_id(prefixo: &str) -> String {
    format!("{prefixo}-{}", sorteio(4))
}

/// Bytes sorteados, em hexadecimal.
pub fn sorteio(bytes: usize) -> String {
    use ring::rand::SecureRandom;
    let mut v = vec![0u8; bytes];
    ring::rand::SystemRandom::new().fill(&mut v).expect("o sistema não sorteou");
    v.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn agora_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Uma linha de chave e valor: param, header, campo de formulário ou variável.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linha {
    pub chave: String,
    pub valor: String,
    pub ligada: bool,
    pub secreta: bool,
    /// O mapa como veio do arquivo, para nada que não conheço se perder nem mudar de lugar.
    pub cru: Mapa,
}

impl Linha {
    pub fn nova(chave: impl Into<String>, valor: impl Into<String>) -> Self {
        Self { chave: chave.into(), valor: valor.into(), ligada: true, ..Default::default() }
    }
    pub fn segredo(chave: impl Into<String>, valor: impl Into<String>) -> Self {
        Self { secreta: true, ..Self::nova(chave, valor) }
    }
    pub fn desligada(mut self, sim: bool) -> Self {
        self.ligada = !sim;
        self
    }
    pub fn vazia(&self) -> bool {
        self.chave.is_empty() && self.valor.is_empty()
    }
    /// Num formulário, a linha que manda um arquivo.
    pub fn e_arquivo(&self) -> bool {
        self.cru.get("type").and_then(Value::as_str) == Some("file")
    }
    pub fn virar_arquivo(&mut self, sim: bool) {
        if sim { drop(self.cru.insert("type".into(), "file".into())) } else { drop(self.cru.shift_remove("type")) }
    }

    pub fn ler(v: &Value) -> Option<Self> {
        let cru = v.as_object()?.clone();
        Some(Self {
            chave: cru.get("key").map(texto_de).unwrap_or_default(),
            valor: cru.get("value").map(texto_de).unwrap_or_default(),
            ligada: cru.get("enabled").is_none_or(|v| verdade(v, true)),
            secreta: cru.get("secret").is_some_and(|v| verdade(v, false)),
            cru,
        })
    }

    pub fn escrever(&self) -> Value {
        let mut m = self.cru.clone();
        let mut por = |nome: &str, novo: &str| {
            // Um nulo ou um número escrito na mão fica como está enquanto ninguém mexe.
            if m.get(nome).is_none_or(|v| texto_de(v) != novo) {
                m.insert(nome.into(), novo.into());
            }
        };
        por("key", &self.chave);
        por("value", &self.valor);
        let mut marca = |nome: &str, novo: bool, padrao: bool, sempre: bool| match m.get(nome) {
            Some(v) if verdade(v, padrao) == novo => {}
            None if novo == padrao && !sempre => {}
            _ => drop(m.insert(nome.into(), novo.into())),
        };
        marca("enabled", self.ligada, true, self.cru.is_empty());
        marca("secret", self.secreta, false, false);
        Value::Object(m)
    }
}

pub fn ler_linhas(v: Option<&Value>) -> Vec<Linha> {
    v.and_then(Value::as_array).map(|v| v.iter().filter_map(Linha::ler).collect()).unwrap_or_default()
}

pub fn escrever_linhas(v: &[Linha]) -> Value {
    v.iter().filter(|l| !l.vazia()).map(Linha::escrever).collect()
}

/// Só as linhas ligadas e com nome.
pub fn ativas(v: &[Linha]) -> impl Iterator<Item = &Linha> {
    v.iter().filter(|l| l.ligada && !l.chave.trim().is_empty())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TipoDeAuth {
    #[default]
    Herdar,
    Nenhuma,
    Bearer,
    Basic,
    Chave,
    OAuth2,
}

impl TipoDeAuth {
    pub const TODOS: [Self; 6] = [Self::Herdar, Self::Nenhuma, Self::Bearer, Self::Basic, Self::Chave, Self::OAuth2];
    pub fn chave(self) -> &'static str {
        match self {
            Self::Herdar => "inherit",
            Self::Nenhuma => "none",
            Self::Bearer => "bearer",
            Self::Basic => "basic",
            Self::Chave => "apikey",
            Self::OAuth2 => "oauth2",
        }
    }
    pub fn nome(self) -> &'static str {
        match self {
            Self::Herdar => "Herdar",
            Self::Nenhuma => "Sem autenticação",
            Self::Bearer => "Bearer token",
            Self::Basic => "Usuário e senha",
            Self::Chave => "Chave de API",
            Self::OAuth2 => "OAuth2 por credencial",
        }
    }
}

/// A autenticação fica como o mapa do arquivo, porque cada tipo tem os campos dele e trocar de
/// tipo não pode apagar o que já foi digitado no outro.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Auth(pub Mapa);

impl Auth {
    pub fn nova(tipo: TipoDeAuth, campos: &[(&str, &str)]) -> Self {
        let mut m = Mapa::from_iter([("type".to_owned(), Value::from(tipo.chave()))]);
        m.extend(campos.iter().map(|(k, v)| ((*k).to_owned(), Value::from(*v))));
        Self(m)
    }
    pub fn tipo(&self) -> TipoDeAuth {
        let t = self.0.get("type").map(texto_de).unwrap_or_default();
        TipoDeAuth::TODOS.into_iter().find(|x| x.chave() == t).unwrap_or_default()
    }
    pub fn trocar(&mut self, t: TipoDeAuth) {
        self.0.insert("type".into(), t.chave().into());
    }
    pub fn campo(&self, nome: &str) -> String {
        self.0.get(nome).map(texto_de).unwrap_or_default()
    }
    pub fn por(&mut self, nome: &str, valor: &str) {
        if self.campo(nome) != valor {
            self.0.insert(nome.into(), valor.into());
        }
    }
    /// Uma auth que não diz nada é o mesmo que nenhuma.
    pub fn vazia(&self) -> bool {
        self.tipo() == TipoDeAuth::Herdar && self.0.keys().all(|k| k == "type")
    }
    pub fn ler(v: Option<&Value>) -> Self {
        Self(v.and_then(Value::as_object).cloned().unwrap_or_default())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Modo {
    #[default]
    Nenhum,
    Json,
    Texto,
    Formulario,
    Partes,
    GraphQl,
    Arquivo,
}

impl Modo {
    pub const TODOS: [Self; 7] = [Self::Nenhum, Self::Json, Self::Texto, Self::Formulario, Self::Partes, Self::GraphQl, Self::Arquivo];
    pub fn chave(self) -> &'static str {
        match self {
            Self::Nenhum => "none",
            Self::Json => "json",
            Self::Texto => "raw",
            Self::Formulario => "form",
            Self::Partes => "multipart",
            Self::GraphQl => "graphql",
            Self::Arquivo => "file",
        }
    }
    pub fn nome(self) -> &'static str {
        match self {
            Self::Nenhum => "Sem corpo",
            Self::Json => "JSON",
            Self::Texto => "Texto",
            Self::Formulario => "Formulário",
            Self::Partes => "Multipart",
            Self::GraphQl => "GraphQL",
            Self::Arquivo => "Arquivo",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Corpo {
    pub modo: Modo,
    pub texto: String,
    /// Campos do multipart. O formulário comum mora no texto, já codificado, como sempre foi.
    pub partes: Vec<Linha>,
    /// Variáveis do GraphQL, em JSON.
    pub variaveis: String,
    pub arquivo: String,
    pub cru: Mapa,
}

impl Corpo {
    pub fn novo(modo: Modo, texto: impl Into<String>) -> Self {
        Self { modo, texto: texto.into(), ..Default::default() }
    }
    fn ler(v: Option<&Value>) -> Self {
        let Some(v) = v else { return Self::default() };
        let Some(m) = v.as_object() else {
            let t = texto_de(v);
            return if t.is_empty() { Self::default() } else { Self::novo(Modo::Texto, t) };
        };
        let modo = m.get("mode").map(texto_de).unwrap_or_default();
        Self {
            modo: Modo::TODOS.into_iter().find(|x| x.chave() == modo).unwrap_or(if modo.is_empty() { Modo::Nenhum } else { Modo::Texto }),
            texto: m.get("raw").map(texto_de).unwrap_or_default(),
            partes: ler_linhas(m.get("parts")),
            variaveis: m.get("variables").map(texto_de).unwrap_or_default(),
            arquivo: m.get("file").map(texto_de).unwrap_or_default(),
            cru: m.clone(),
        }
    }
    fn escrever(&self) -> Value {
        let mut m = self.cru.clone();
        m.insert("mode".into(), self.modo.chave().into());
        m.insert("raw".into(), self.texto.clone().into());
        let mut por = |nome: &str, v: Value, vazio: bool| if vazio { drop(m.shift_remove(nome)) } else { drop(m.insert(nome.into(), v)) };
        por("parts", escrever_linhas(&self.partes), self.partes.iter().all(Linha::vazia));
        por("variables", self.variaveis.clone().into(), self.variaveis.is_empty());
        por("file", self.arquivo.clone().into(), self.arquivo.is_empty());
        Value::Object(m)
    }
}

/// O que cada request pode mudar no envio.
#[derive(Clone, Debug, PartialEq)]
pub struct Ajustes {
    /// Segundos até desistir. Zero espera o tempo que for.
    pub limite: f64,
    pub conferir: bool,
    pub seguir: bool,
    pub cru: Mapa,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self { limite: 0., conferir: true, seguir: true, cru: Mapa::new() }
    }
}

impl Ajustes {
    fn ler(v: Option<&Value>) -> Self {
        let cru = v.and_then(Value::as_object).cloned().unwrap_or_default();
        let limite = cru.get("timeout").and_then(|v| texto_de(v).trim().parse::<f64>().ok()).filter(|n| n.is_finite() && *n > 0.).unwrap_or(0.);
        Self { limite, conferir: cru.get("verifyTls").is_none_or(|v| verdade(v, true)), seguir: cru.get("followRedirects").is_none_or(|v| verdade(v, true)), cru }
    }
    fn escrever(&self) -> Option<Value> {
        let velho = Self::ler(Some(&Value::Object(self.cru.clone())));
        let mut m = self.cru.clone();
        if velho.limite != self.limite {
            m.insert("timeout".into(), if self.limite.fract() == 0. { json!(self.limite as i64) } else { json!(self.limite) });
        }
        if velho.conferir != self.conferir {
            m.insert("verifyTls".into(), self.conferir.into());
        }
        if velho.seguir != self.seguir {
            m.insert("followRedirects".into(), self.seguir.into());
        }
        (!m.is_empty()).then_some(Value::Object(m))
    }
}

/// O que fazer com a resposta quando ela chega: guardar um pedaço numa variável, ou conferir.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Regra {
    /// Caminho no JSON, como `data.token`. Também `status`, `tempo`, `header.Nome` e `corpo`.
    pub onde: String,
    pub conta: Conta,
    /// Nome da variável, ou o valor esperado.
    pub alvo: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Conta {
    #[default]
    Guardar,
    Igual,
    Diferente,
    Contem,
    Maior,
    Menor,
    Existe,
}

impl Conta {
    pub const TODAS: [Self; 7] = [Self::Guardar, Self::Igual, Self::Diferente, Self::Contem, Self::Maior, Self::Menor, Self::Existe];
    pub fn chave(self) -> &'static str {
        match self {
            Self::Guardar => "save",
            Self::Igual => "equals",
            Self::Diferente => "differs",
            Self::Contem => "contains",
            Self::Maior => "above",
            Self::Menor => "below",
            Self::Existe => "exists",
        }
    }
    pub fn nome(self) -> &'static str {
        match self {
            Self::Guardar => "guardar em",
            Self::Igual => "é igual a",
            Self::Diferente => "é diferente de",
            Self::Contem => "contém",
            Self::Maior => "é maior que",
            Self::Menor => "é menor que",
            Self::Existe => "existe",
        }
    }
}

impl Regra {
    fn ler(v: &Value) -> Option<Self> {
        let m = v.as_object()?;
        let t = |n: &str| m.get(n).map(texto_de).unwrap_or_default();
        let conta = t("do");
        Some(Self { onde: t("from"), conta: Conta::TODAS.into_iter().find(|c| c.chave() == conta).unwrap_or_default(), alvo: t("to") })
    }
    fn escrever(&self) -> Value {
        json!({"from": self.onde, "do": self.conta.chave(), "to": self.alvo})
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub metodo: String,
    pub url: String,
    pub params: Vec<Linha>,
    pub headers: Vec<Linha>,
    pub corpo: Corpo,
    pub auth: Auth,
    pub ajustes: Ajustes,
    pub docs: String,
    pub regras: Vec<Regra>,
    pub favorito: bool,
    pub exemplos: Vec<Value>,
}

/// O que se edita numa aba, já com as formas equivalentes reduzidas a uma só.
#[derive(PartialEq)]
pub struct Retrato<'a> {
    metodo: String,
    url: &'a str,
    params: Vec<(&'a str, &'a str, bool)>,
    headers: Vec<(&'a str, &'a str, bool)>,
    corpo: (Modo, &'a str, Vec<(&'a str, &'a str, bool, bool)>, &'a str, &'a str),
    auth: Option<&'a Mapa>,
    docs: &'a str,
    regras: &'a [Regra],
    ajustes: (f64, bool, bool),
}

impl Request {
    pub fn novo(metodo: &str, url: &str) -> Self {
        Self { metodo: metodo.into(), url: url.into(), ..Default::default() }
    }

    pub fn retrato(&self) -> Retrato<'_> {
        fn pares(v: &[Linha]) -> Vec<(&str, &str, bool)> {
            v.iter().filter(|l| !l.vazia()).map(|l| (l.chave.as_str(), l.valor.as_str(), l.ligada)).collect()
        }
        Retrato {
            metodo: self.metodo.to_uppercase(),
            url: &self.url,
            params: pares(&self.params),
            headers: pares(&self.headers),
            corpo: (
                self.corpo.modo,
                &self.corpo.texto,
                self.corpo.partes.iter().filter(|l| !l.vazia()).map(|l| (l.chave.as_str(), l.valor.as_str(), l.ligada, l.e_arquivo())).collect(),
                &self.corpo.variaveis,
                &self.corpo.arquivo,
            ),
            auth: (!self.auth.vazia()).then_some(&self.auth.0),
            docs: &self.docs,
            regras: &self.regras,
            ajustes: (self.ajustes.limite, self.ajustes.conferir, self.ajustes.seguir),
        }
    }

    /// A query escrita na url passa para a lista, que é quem manda no envio.
    pub fn separar_query(&mut self) {
        let (url, query) = partir_url(&self.url);
        let Some(query) = query else { return };
        self.url = url;
        if !ativas(&self.params).any(|_| true) {
            let novos = ler_query(&query);
            self.params.retain(|p| !p.vazia());
            self.params.splice(0..0, novos);
        }
    }

    /// A url como ela é digitada: com a query dos params ligados.
    pub fn url_inteira(&self) -> String {
        juntar_url(&self.url, &self.params)
    }
}

/// Separa a url da query. O que vem depois do `#` continua na url.
pub fn partir_url(url: &str) -> (String, Option<String>) {
    let (antes, ancora) = url.split_once('#').map_or((url, None), |(a, b)| (a, Some(b)));
    let (base, query) = antes.split_once('?').map_or((antes, None), |(a, b)| (a, Some(b)));
    (format!("{base}{}", ancora.map(|a| format!("#{a}")).unwrap_or_default()), query.map(str::to_owned))
}

pub fn juntar_url(url: &str, params: &[Linha]) -> String {
    let query: Vec<String> = ativas(params).map(|p| if p.valor.is_empty() { protegido(&p.chave) } else { format!("{}={}", protegido(&p.chave), protegido(&p.valor)) }).collect();
    if query.is_empty() {
        return url.into();
    }
    let (base, ancora) = url.split_once('#').map_or((url, None), |(a, b)| (a, Some(b)));
    format!("{base}?{}{}", query.join("&"), ancora.map(|a| format!("#{a}")).unwrap_or_default())
}

/// Na barra de endereço só troca o que confundiria a leitura de volta.
fn protegido(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '&' | '#' | '+' | '%' | '\n' | '\r' => c.to_string().bytes().for_each(|b| s.push_str(&format!("%{b:02X}"))),
            ' ' => s.push('+'),
            c => s.push(c),
        }
    }
    s
}

pub fn ler_query(q: &str) -> Vec<Linha> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').map_or_else(|| Linha::nova(decodificar(p), ""), |(k, v)| Linha::nova(decodificar(k), decodificar(v)))).collect()
}

/// Desfaz o `%20` e o `+`. Um `%` solto fica como está.
pub fn decodificar(t: &str) -> String {
    let b = t.as_bytes();
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let par = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], par) {
            (_, Some(n)) => {
                v.push(n);
                i += 2;
            }
            (b'+', _) => v.push(b' '),
            (c, _) => v.push(c),
        }
        i += 1;
    }
    String::from_utf8(v).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Codifica como um formulário: letras, números e poucos sinais passam, o resto vira `%XX`.
pub fn codificar(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    for b in t.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => s.push(b as char),
            b' ' => s.push('+'),
            b => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

pub fn codificar_pares<'a>(v: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    v.into_iter().map(|(k, v)| format!("{}={}", codificar(k), codificar(v))).collect::<Vec<_>>().join("&")
}

/// O formulário mora no texto já codificado. As variáveis ficam legíveis nele.
pub fn formulario_de(linhas: &[Linha]) -> String {
    ativas(linhas).map(|l| format!("{}={}", com_variaveis(&l.chave), com_variaveis(&l.valor))).collect::<Vec<_>>().join("&")
}

/// Codifica tudo menos o que está entre chaves duplas.
fn com_variaveis(t: &str) -> String {
    let mut s = String::new();
    let mut resto = t;
    while let Some(i) = resto.find("{{") {
        let Some(f) = resto[i..].find("}}") else { break };
        s.push_str(&codificar(&resto[..i]));
        s.push_str(&resto[i..i + f + 2]);
        resto = &resto[i + f + 2..];
    }
    s + &codificar(resto)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Especie {
    Collection,
    Pasta,
    Request,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Conteudo {
    Grupo(Grupo),
    Request(Box<Request>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grupo {
    pub variaveis: Vec<Linha>,
    pub auth: Auth,
    pub itens: Vec<No>,
    pub aberto: bool,
}

/// Um item da árvore.
#[derive(Clone, Debug, PartialEq)]
pub struct No {
    pub id: String,
    pub nome: String,
    pub conteudo: Conteudo,
    /// Campos do arquivo que não conheço, guardados para voltarem na gravação.
    pub resto: Mapa,
}

impl No {
    pub fn grupo(prefixo: &str, nome: impl Into<String>, itens: Vec<No>) -> Self {
        Self { id: novo_id(prefixo), nome: nome.into(), conteudo: Conteudo::Grupo(Grupo { itens, ..Default::default() }), resto: Mapa::new() }
    }
    pub fn collection(nome: impl Into<String>, itens: Vec<No>) -> Self {
        Self::grupo("col", nome, itens)
    }
    pub fn pasta(nome: impl Into<String>, itens: Vec<No>) -> Self {
        Self::grupo("fld", nome, itens)
    }
    pub fn request(nome: impl Into<String>, r: Request) -> Self {
        Self { id: novo_id("req"), nome: nome.into(), conteudo: Conteudo::Request(Box::new(r)), resto: Mapa::new() }
    }
    pub fn com_origem(mut self, de: &str, id: impl Into<Value>) -> Self {
        self.resto.insert("origin".into(), json!({ de: id.into() }));
        self
    }
    pub fn como_grupo(&self) -> Option<&Grupo> {
        if let Conteudo::Grupo(g) = &self.conteudo { Some(g) } else { None }
    }
    pub fn grupo_mut(&mut self) -> Option<&mut Grupo> {
        if let Conteudo::Grupo(g) = &mut self.conteudo { Some(g) } else { None }
    }
    pub fn como_request(&self) -> Option<&Request> {
        if let Conteudo::Request(r) = &self.conteudo { Some(r) } else { None }
    }
    pub fn request_mut(&mut self) -> Option<&mut Request> {
        if let Conteudo::Request(r) = &mut self.conteudo { Some(r) } else { None }
    }
    pub fn e_request(&self) -> bool {
        self.como_request().is_some()
    }
    pub fn itens(&self) -> &[No] {
        self.como_grupo().map_or(&[], |g| &g.itens)
    }
    /// Quantos requests há aqui dentro, em qualquer nível.
    pub fn quantos(&self) -> usize {
        if self.e_request() { 1 } else { self.itens().iter().map(No::quantos).sum() }
    }
    /// Ids novos para uma cópia.
    pub fn trocar_ids(&mut self) {
        let prefixo = self.id.split('-').next().filter(|p| ["col", "fld", "req"].contains(p)).unwrap_or(if self.e_request() { "req" } else { "fld" }).to_owned();
        self.id = novo_id(&prefixo);
        if let Some(g) = self.grupo_mut() {
            g.itens.iter_mut().for_each(No::trocar_ids);
        }
    }

    /// O que vai para o arquivo deste item, sem os filhos. `segredo` recebe cada variável secreta.
    pub fn para_mapa(&self, seq: usize, segredo: &mut dyn FnMut(&str, &Linha)) -> Mapa {
        let mut m = Mapa::new();
        let mut por = |k: &str, v: Value| {
            let vazio = matches!(&v, Value::Null) || v.as_array().is_some_and(Vec::is_empty) || v.as_object().is_some_and(Mapa::is_empty);
            if !vazio {
                m.insert(k.into(), v);
            }
        };
        por("schemaVersion", 1.into());
        por("id", self.id.clone().into());
        por("seq", seq.into());
        por("name", self.nome.clone().into());
        let auth = |a: &Auth| if a.0.is_empty() { Value::Null } else { Value::Object(a.0.clone()) };
        match &self.conteudo {
            Conteudo::Grupo(g) => {
                por("variables", sem_segredo(&g.variaveis, &self.id, segredo));
                por("auth", auth(&g.auth));
                por("origin", self.resto.get("origin").cloned().unwrap_or_default());
            }
            Conteudo::Request(r) => {
                por("method", if r.metodo.is_empty() { "GET".into() } else { r.metodo.clone().into() });
                por("url", r.url.clone().into());
                por("favorite", if r.favorito { true.into() } else { Value::Null });
                por("params", escrever_linhas(&r.params));
                por("headers", escrever_linhas(&r.headers));
                por("body", r.corpo.escrever());
                por("auth", auth(&r.auth));
                por("settings", r.ajustes.escrever().unwrap_or_default());
                por("docs", r.docs.clone().into());
                por("rules", r.regras.iter().filter(|r| !r.onde.trim().is_empty()).map(Regra::escrever).collect());
                por("examples", r.exemplos.clone().into());
                por("origin", self.resto.get("origin").cloned().unwrap_or_default());
            }
        }
        for (k, v) in &self.resto {
            por(k, v.clone());
        }
        m
    }

    /// Lê o arquivo de um grupo ou de um request. Os segredos ainda não estão aqui.
    pub fn de_mapa(m: Mapa, reserva: &str, request: bool) -> (Self, i64) {
        let t = |k: &str| m.get(k).map(texto_de).unwrap_or_default();
        let ou = |k: &str| Some(t(k)).filter(|t| !t.is_empty()).unwrap_or_else(|| reserva.to_owned());
        let seq = t("seq").trim().parse().unwrap_or(999);
        let conteudo = if request {
            Conteudo::Request(Box::new(Request {
                metodo: Some(t("method")).filter(|t| !t.is_empty()).unwrap_or_else(|| "GET".into()),
                url: t("url"),
                params: ler_linhas(m.get("params")),
                headers: ler_linhas(m.get("headers")),
                corpo: Corpo::ler(m.get("body")),
                auth: Auth::ler(m.get("auth")),
                ajustes: Ajustes::ler(m.get("settings")),
                docs: t("docs"),
                regras: m.get("rules").and_then(Value::as_array).map(|v| v.iter().filter_map(Regra::ler).collect()).unwrap_or_default(),
                favorito: m.get("favorite").is_some_and(|v| verdade(v, false)),
                exemplos: m.get("examples").and_then(Value::as_array).map(|v| v.iter().filter(|e| e.is_object()).cloned().collect()).unwrap_or_default(),
            }))
        } else {
            Conteudo::Grupo(Grupo { variaveis: ler_linhas(m.get("variables")), auth: Auth::ler(m.get("auth")), itens: Vec::new(), aberto: m.get("expanded").is_some_and(|v| verdade(v, false)) })
        };
        let no = Self { id: ou("id"), nome: ou("name"), conteudo, resto: Mapa::new() };
        const SABIDOS: [&str; 19] = [
            "schemaVersion", "id", "seq", "name", "method", "url", "favorite", "params", "headers", "body", "auth", "settings", "docs", "rules", "examples", "variables", "expanded", "items", "type",
        ];
        let resto = m.into_iter().filter(|(k, _)| !SABIDOS.contains(&k.as_str())).collect();
        (Self { resto, ..no }, seq)
    }
}

/// Copia as linhas para o arquivo com o valor secreto tirado, e entrega cada segredo.
pub fn sem_segredo(v: &[Linha], dono: &str, segredo: &mut dyn FnMut(&str, &Linha)) -> Value {
    v.iter()
        .filter(|l| !l.vazia())
        .map(|l| {
            if !l.secreta {
                return l.escrever();
            }
            segredo(dono, l);
            Linha { valor: String::new(), ..l.clone() }.escrever()
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ambiente {
    pub id: String,
    pub nome: String,
    pub valores: Vec<Linha>,
    pub resto: Mapa,
}

impl Ambiente {
    pub fn novo(nome: impl Into<String>, valores: Vec<Linha>) -> Self {
        Self { id: novo_id("env"), nome: nome.into(), valores, resto: Mapa::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Certificado {
    pub host: String,
    pub arquivo: String,
    pub ligado: bool,
    pub cru: Mapa,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ordem {
    #[default]
    Manual,
    Nome,
    Metodo,
    Usado,
    Recente,
}

impl Ordem {
    pub const TODAS: [Self; 5] = [Self::Manual, Self::Nome, Self::Metodo, Self::Usado, Self::Recente];
    pub fn chave(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Nome => "nome",
            Self::Metodo => "metodo",
            Self::Usado => "usado",
            Self::Recente => "recente",
        }
    }
    pub fn nome(self) -> &'static str {
        match self {
            Self::Manual => "Como eu arrumei",
            Self::Nome => "Por nome",
            Self::Metodo => "Por método",
            Self::Usado => "Mais usados primeiro",
            Self::Recente => "Usados há pouco primeiro",
        }
    }
}

/// O workspace inteiro na memória.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arvore {
    pub collections: Vec<No>,
    pub ambientes: Vec<Ambiente>,
    pub ativo: Option<String>,
    pub globais: Vec<Linha>,
    pub certificados: Vec<Certificado>,
    pub ca: String,
    pub servidores: Vec<Mapa>,
    pub ordem: Ordem,
    /// O que mais havia no `settings.yaml`.
    pub resto: Mapa,
}

impl Arvore {
    pub fn ambiente(&self) -> Option<&Ambiente> {
        self.ativo.as_ref().and_then(|id| self.ambientes.iter().find(|a| a.id == *id))
    }

    /// Visita cada item, com a linhagem dele da collection até a pasta mais próxima.
    pub fn andar<'a>(&'a self, f: &mut dyn FnMut(&'a No, &[&'a No])) {
        fn ir<'a>(v: &'a [No], pais: &mut Vec<&'a No>, f: &mut dyn FnMut(&'a No, &[&'a No])) {
            for n in v {
                f(n, pais);
                pais.push(n);
                ir(n.itens(), pais, f);
                pais.pop();
            }
        }
        ir(&self.collections, &mut Vec::new(), f);
    }

    pub fn no(&self, id: &str) -> Option<&No> {
        fn ir<'a>(v: &'a [No], id: &str) -> Option<&'a No> {
            v.iter().find_map(|n| if n.id == id { Some(n) } else { ir(n.itens(), id) })
        }
        ir(&self.collections, id)
    }

    pub fn no_mut(&mut self, id: &str) -> Option<&mut No> {
        fn ir<'a>(v: &'a mut [No], id: &str) -> Option<&'a mut No> {
            for n in v {
                if n.id == id {
                    return Some(n);
                }
                if let Some(g) = n.grupo_mut()
                    && let Some(x) = ir(&mut g.itens, id)
                {
                    return Some(x);
                }
            }
            None
        }
        ir(&mut self.collections, id)
    }

    /// Da collection até o pai direto do item. Vazio para uma collection ou para quem não existe.
    pub fn linhagem(&self, id: &str) -> Vec<&No> {
        let mut achada = Vec::new();
        self.andar(&mut |n, pais| {
            if n.id == id {
                achada = pais.to_vec();
            }
        });
        achada
    }

    /// `Collection / pasta / nome`, como o histórico guarda.
    pub fn caminho(&self, id: &str) -> String {
        let mut c = String::new();
        self.andar(&mut |n, pais| {
            if n.id == id {
                c = pais.iter().map(|p| p.nome.as_str()).chain([n.nome.as_str()]).collect::<Vec<_>>().join(" / ");
            }
        });
        c
    }

    /// Tira o item da árvore e devolve com o lugar onde ele estava.
    pub fn tirar(&mut self, id: &str) -> Option<(No, Option<String>, usize)> {
        fn ir(v: &mut Vec<No>, pai: Option<&str>, id: &str) -> Option<(No, Option<String>, usize)> {
            if let Some(i) = v.iter().position(|n| n.id == id) {
                return Some((v.remove(i), pai.map(str::to_owned), i));
            }
            v.iter_mut().find_map(|n| {
                let nome = n.id.clone();
                ir(&mut n.grupo_mut()?.itens, Some(&nome), id)
            })
        }
        ir(&mut self.collections, None, id)
    }

    /// Põe um item dentro de um grupo, ou entre as collections quando `pai` é nada.
    pub fn por(&mut self, no: No, pai: Option<&str>, lugar: usize) -> bool {
        let v = match pai {
            None => &mut self.collections,
            Some(p) => match self.no_mut(p).and_then(No::grupo_mut) {
                Some(g) => &mut g.itens,
                None => return false,
            },
        };
        let lugar = lugar.min(v.len());
        v.insert(lugar, no);
        true
    }

    pub fn contem(&self, dentro_de: &str, id: &str) -> bool {
        dentro_de == id || self.linhagem(id).iter().any(|n| n.id == dentro_de)
    }

    pub fn total(&self) -> usize {
        self.collections.iter().map(No::quantos).sum()
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn url_e_params_sao_o_mesmo_dado() {
        let mut r = Request::novo("get", "http://a.b/c?x=1&nome=jo%C3%A3o+da+silva&vazio&{{k}}={{v}}#fim");
        r.separar_query();
        assert_eq!(r.url, "http://a.b/c#fim");
        let v: Vec<_> = r.params.iter().map(|p| (p.chave.as_str(), p.valor.as_str())).collect();
        assert_eq!(v, [("x", "1"), ("nome", "joão da silva"), ("vazio", ""), ("{{k}}", "{{v}}")]);
        assert_eq!(r.url_inteira(), "http://a.b/c?x=1&nome=joão+da+silva&vazio&{{k}}={{v}}#fim");
        r.params[0].valor = "a&b+c%".into();
        let mut s = Request::novo("GET", &r.url_inteira());
        s.separar_query();
        assert_eq!(s.params[0].valor, "a&b+c%");
        assert_eq!(decodificar("100%"), "100%");
        assert_eq!(codificar_pares([("a b", "ç&")]), "a+b=%C3%A7%26");
        assert_eq!(formulario_de(&[Linha::nova("a", "x {{y}} z")]), "a=x+{{y}}+z");
    }

    #[test]
    fn linha_guarda_o_que_nao_conhece() {
        let v = json!({"key": "porta", "value": 8080, "description": "a porta"});
        let mut l = Linha::ler(&v).unwrap();
        assert_eq!(l.valor, "8080");
        assert_eq!(l.escrever(), v, "ninguém mexeu, nada muda");
        l.ligada = false;
        l.valor = "9".into();
        assert_eq!(l.escrever(), json!({"key": "porta", "value": "9", "description": "a porta", "enabled": false}));
        assert_eq!(Linha::nova("a", "b").escrever(), json!({"key": "a", "value": "b", "enabled": true}));
        assert_eq!(Linha::segredo("a", "b").escrever(), json!({"key": "a", "value": "b", "enabled": true, "secret": true}));
    }

    #[test]
    fn mover_na_arvore() {
        let mut a = Arvore { collections: vec![No::collection("A", vec![No::pasta("P", vec![No::request("R", Request::novo("GET", "x"))])]), No::collection("B", vec![])], ..Default::default() };
        let id = a.collections[0].itens()[0].itens()[0].id.clone();
        assert_eq!(a.caminho(&id), "A / P / R");
        assert_eq!(a.linhagem(&id).iter().map(|n| n.nome.as_str()).collect::<Vec<_>>(), ["A", "P"]);
        let (n, pai, lugar) = a.tirar(&id).unwrap();
        assert_eq!((pai.as_deref(), lugar), (Some(a.collections[0].itens()[0].id.as_str()), 0));
        let b = a.collections[1].id.clone();
        assert!(a.por(n, Some(&b), 9));
        assert_eq!(a.caminho(&id), "B / R");
        assert!(a.contem(&b, &id));
        assert_eq!(a.total(), 1);
    }

    #[test]
    fn formas_iguais_nao_contam_como_mudanca() {
        let (a, _) = No::de_mapa(json!({"name": "x", "method": "get", "url": "u", "auth": {"type": "inherit"}, "settings": {"timeout": "abc"}}).as_object().unwrap().clone(), "x", true);
        let b = Request::novo("GET", "u");
        assert!(a.como_request().unwrap().retrato() == b.retrato());
        let c = Request { docs: "oi".into(), ..b.clone() };
        assert!(c.retrato() != b.retrato());
    }
}
