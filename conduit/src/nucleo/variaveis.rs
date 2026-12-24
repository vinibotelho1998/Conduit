//! `{{variável}}`: de onde vem cada uma, o valor que vale e como esconder os segredos.
use super::modelo::{Arvore, Linha, No, ativas, codificar, sorteio};
use regex::Regex;
use std::{
    collections::{BTreeMap, HashSet},
    sync::LazyLock,
};

pub static MARCA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{\s*([\w.$-]+)\s*\}\}").unwrap());

/// Do mais geral para o mais específico. Ambiente ganha de pasta de propósito: trocar para
/// produção tem que trocar tudo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Escopo {
    Globais,
    Collection,
    Pasta,
    Ambiente,
    Execucao,
}

impl Escopo {
    pub fn nome(self) -> &'static str {
        match self {
            Self::Globais => "globais",
            Self::Collection => "collection",
            Self::Pasta => "pasta",
            Self::Ambiente => "ambiente",
            Self::Execucao => "esta execução",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variavel {
    pub valor: String,
    pub secreta: bool,
    pub escopo: Escopo,
    /// Nome de quem guarda, e o id dele quando tem.
    pub origem: String,
    pub dono: String,
    /// Os outros lugares com este nome, que perderam a disputa.
    pub perdidas: Vec<(Escopo, String, String)>,
}

impl Variavel {
    /// Para mostrar sem revelar.
    pub fn mostrada(&self) -> String {
        if !self.secreta || self.valor.is_empty() {
            return self.valor.clone();
        }
        "•".repeat(8)
    }
}

pub type Variaveis = BTreeMap<String, Variavel>;

/// Junta tudo que vale para um request com esta linhagem.
pub fn juntar(a: &Arvore, linhagem: &[&No], execucao: &[(String, String)]) -> Variaveis {
    let mut v = Variaveis::new();
    let mut por = |linhas: &[Linha], escopo, origem: &str, dono: &str| {
        for l in ativas(linhas) {
            let nova = Variavel { valor: l.valor.clone(), secreta: l.secreta, escopo, origem: origem.into(), dono: dono.into(), perdidas: Vec::new() };
            let nome = l.chave.trim().to_owned();
            let velha = v.insert(nome.clone(), nova);
            if let (Some(mut velha), Some(n)) = (velha, v.get_mut(&nome)) {
                n.perdidas = std::mem::take(&mut velha.perdidas);
                n.perdidas.push((velha.escopo, velha.origem.clone(), velha.mostrada()));
            }
        }
    };
    por(&a.globais, Escopo::Globais, "Globais", GLOBAIS);
    for (i, n) in linhagem.iter().enumerate() {
        if let Some(g) = n.como_grupo() {
            por(&g.variaveis, if i == 0 { Escopo::Collection } else { Escopo::Pasta }, &n.nome, &n.id);
        }
    }
    if let Some(e) = a.ambiente() {
        por(&e.valores, Escopo::Ambiente, &e.nome, &e.id);
    }
    let linhas: Vec<Linha> = execucao.iter().map(|(k, v)| Linha::nova(k, v)).collect();
    por(&linhas, Escopo::Execucao, "esta execução", "");
    v
}

/// Dono das globais no cofre.
pub const GLOBAIS: &str = "__globais__";

/// As que nascem na hora do envio, com os nomes do Postman.
pub const DINAMICAS: [(&str, &str); 7] = [
    ("$guid", "UUID novo a cada envio"),
    ("$randomUUID", "o mesmo que $guid"),
    ("$timestamp", "segundos desde 1970"),
    ("$isoTimestamp", "data e hora em UTC, no formato ISO"),
    ("$randomInt", "número inteiro de 0 a 1000"),
    ("$randomAlphaNumeric", "16 letras e números"),
    ("$randomHex", "32 caracteres hexadecimais"),
];

fn gerar(nome: &str) -> Option<String> {
    let numero = || u64::from_str_radix(&sorteio(7), 16).unwrap_or(0);
    Some(match nome {
        "$guid" | "$randomUUID" => {
            let h = sorteio(16);
            let variante = ["8", "9", "a", "b"][usize::from_str_radix(&h[16..17], 16).unwrap_or(0) % 4];
            format!("{}-{}-4{}-{variante}{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..])
        }
        "$timestamp" => chrono::Utc::now().timestamp().to_string(),
        "$isoTimestamp" => chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        "$randomInt" => (numero() % 1001).to_string(),
        "$randomAlphaNumeric" => {
            let letras: Vec<char> = ('a'..='z').chain('A'..='Z').chain('0'..='9').collect();
            (0..16).map(|_| letras[(numero() % 62) as usize]).collect()
        }
        "$randomHex" => sorteio(16),
        _ => return None,
    })
}

/// Troca as variáveis por valores e anota o que faltou e o que era segredo.
pub struct Troca<'a> {
    pub v: &'a Variaveis,
    pub faltam: Vec<String>,
    pub segredos: Vec<(String, String)>,
    /// Deixa cada segredo como `{{nome}}`, para gerar código que pode ser colado por aí.
    pub esconder: bool,
}

impl<'a> Troca<'a> {
    pub fn nova(v: &'a Variaveis) -> Self {
        Self { v, faltam: Vec::new(), segredos: Vec::new(), esconder: false }
    }

    /// Um valor montado que também não pode aparecer no histórico.
    pub fn guardar_segredo(&mut self, nome: &str, valor: &str) {
        if !valor.is_empty() && !self.esconder {
            self.segredos.push((nome.into(), valor.into()));
        }
    }

    pub fn em(&mut self, t: &str) -> String {
        if !t.contains("{{") {
            return t.to_owned();
        }
        // Uma variável pode apontar para outra. O limite segura as que apontam para si mesmas.
        let mut t = t.to_owned();
        for volta in 0..6 {
            let mut trocou = false;
            let nova = MARCA
                .replace_all(&t, |c: &regex::Captures| {
                    let nome = &c[1];
                    if nome.starts_with('$') {
                        if let Some(g) = gerar(nome) {
                            return g;
                        }
                    } else if let Some(v) = self.v.get(nome) {
                        if v.secreta && !v.valor.is_empty() {
                            if self.esconder {
                                return c[0].to_owned();
                            }
                            self.segredos.push((nome.to_owned(), v.valor.clone()));
                        }
                        trocou |= v.valor.contains("{{");
                        return v.valor.clone();
                    }
                    if !self.faltam.iter().any(|f| f == nome) {
                        self.faltam.push(nome.to_owned());
                    }
                    c[0].to_owned()
                })
                .into_owned();
            t = nova;
            if !trocou || volta == 5 {
                break;
            }
        }
        t
    }
}

/// Os nomes usados num texto, sem as que nascem no envio.
pub fn usadas(t: &str) -> impl Iterator<Item = &str> {
    MARCA.captures_iter(t).map(|c| c.get(1).unwrap().as_str()).filter(|n| !n.starts_with('$'))
}

/// Troca o valor de cada segredo por `{{nome}}`, inclusive nas formas codificadas em URL e em JSON.
pub fn esconder(t: &str, segredos: &[(String, String)]) -> String {
    if t.is_empty() || segredos.is_empty() {
        return t.to_owned();
    }
    let mut trocas: Vec<(String, &str)> = Vec::new();
    let mut vistos = HashSet::new();
    let mut ordem: Vec<_> = segredos.iter().filter(|(_, v)| !v.is_empty()).collect();
    ordem.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    for (nome, valor) in ordem {
        let c = codificar(valor);
        let json = serde_json::to_string(valor).unwrap_or_default();
        let ascii: String = json.chars().map(|c| if c.is_ascii() { c.to_string() } else { c.encode_utf16(&mut [0; 2]).iter().map(|u| format!("\\u{u:04x}")).collect() }).collect();
        for forma in [valor.clone(), c.replace('+', "%20"), c, json[1..json.len() - 1].to_owned(), ascii[1..ascii.len() - 1].to_owned()] {
            if vistos.insert(forma.clone()) {
                trocas.push((forma, nome));
            }
        }
    }
    trocas.sort_by_key(|(f, _)| std::cmp::Reverse(f.len()));
    // Uma passada só: um segredo curto não pode mexer no nome que acabou de entrar.
    let r = Regex::new(&trocas.iter().map(|(f, _)| regex::escape(f)).collect::<Vec<_>>().join("|")).unwrap();
    r.replace_all(t, |c: &regex::Captures| trocas.iter().find(|(f, _)| *f == c[0]).map_or_else(String::new, |(_, n)| format!("{{{{{n}}}}}"))).into_owned()
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::nucleo::modelo::{Ambiente, Conteudo, Request};

    fn arvore() -> (Arvore, String) {
        let mut pasta = No::pasta("p", vec![No::request("r", Request::novo("GET", "x"))]);
        let id = pasta.itens()[0].id.clone();
        let com = |n: &mut No, v: Vec<Linha>| if let Conteudo::Grupo(g) = &mut n.conteudo { g.variaveis = v };
        com(&mut pasta, vec![Linha::nova("uf", "RJ"), Linha::nova("so_pasta", "1")]);
        let mut c = No::collection("c", vec![pasta]);
        com(&mut c, vec![Linha::nova("uf", "BA")]);
        let e = Ambiente::novo("publico", vec![Linha::nova("uf", "MT"), Linha::segredo("token", "abc123"), Linha::nova("base", "http://{{host}}"), Linha::nova("host", "a.b"), Linha::nova("fora", "x").desligada(true)]);
        let a = Arvore { collections: vec![c], ativo: Some(e.id.clone()), ambientes: vec![e], globais: vec![Linha::nova("uf", "SP")], ..Default::default() };
        (a, id)
    }

    #[test]
    fn ambiente_ganha_e_diz_quem_perdeu() {
        let (a, id) = arvore();
        let v = juntar(&a, &a.linhagem(&id), &[]);
        assert_eq!((v["uf"].valor.as_str(), v["uf"].escopo), ("MT", Escopo::Ambiente));
        assert_eq!(v["uf"].perdidas.iter().map(|p| p.2.as_str()).collect::<Vec<_>>(), ["SP", "BA", "RJ"]);
        assert_eq!(v["so_pasta"].escopo, Escopo::Pasta);
        assert!(!v.contains_key("fora"));
        assert_eq!(v["token"].mostrada(), "••••••••");
        assert_eq!(juntar(&a, &a.linhagem(&id), &[("uf".into(), "AC".into())])["uf"].valor, "AC");
    }

    #[test]
    fn troca_e_anota() {
        let (a, id) = arvore();
        let v = juntar(&a, &a.linhagem(&id), &[]);
        let mut t = Troca::nova(&v);
        assert_eq!(t.em("{{base}}/{{ uf }}?t={{token}}&x={{nada}}"), "http://a.b/MT?t=abc123&x={{nada}}");
        assert_eq!(t.faltam, ["nada"]);
        assert_eq!(t.segredos, [("token".to_owned(), "abc123".to_owned())]);
        let g = t.em("{{$guid}}");
        assert!(g.len() == 36 && g.as_bytes()[14] == b'4', "{g}");
        assert_ne!(g, t.em("{{$guid}}"));
        t.esconder = true;
        assert_eq!(t.em("{{token}} {{uf}}"), "{{token}} MT");
    }

    #[test]
    fn segredo_some_de_todo_jeito() {
        let s = vec![("curto".to_owned(), "abc".to_owned()), ("senha".to_owned(), "abc é/\"1".to_owned())];
        assert_eq!(esconder("x abc é/\"1 y", &s), "x {{senha}} y");
        assert_eq!(esconder("q=abc%20%C3%A9%2F%221&z=abc+%C3%A9%2F%221", &s), "q={{senha}}&z={{senha}}");
        assert_eq!(esconder(r#"{"a":"abc é/\"1","b":"abc \u00e9/\"1","c":"abc"}"#, &s), r#"{"a":"{{senha}}","b":"{{senha}}","c":"{{curto}}"}"#);
    }
}
