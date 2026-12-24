//! JSON sem mudar uma vírgula do que veio: os números continuam com os mesmos dígitos, as chaves
//! na mesma ordem e as repetidas continuam lá. Guarda pedaços do texto original em vez de valores.
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Objeto,
    Lista,
    Texto,
    Numero,
    Logico,
    Nulo,
    /// `{{nome}}` fora de aspas, que só existe no corpo de um request.
    Variavel,
}

#[derive(Clone, Debug)]
pub struct NoJson {
    pub tipo: Tipo,
    pub nivel: u16,
    /// Com as aspas, como está no texto.
    pub chave: Option<Range<usize>>,
    pub valor: Range<usize>,
    pub pai: usize,
    /// O lugar dele entre os irmãos.
    pub lugar: usize,
    pub filhos: usize,
    /// O primeiro nó depois de tudo que está aqui dentro.
    pub fim: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Json {
    pub texto: String,
    pub nos: Vec<NoJson>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Erro {
    pub lugar: usize,
    pub linha: usize,
    pub coluna: usize,
    pub motivo: String,
}

impl std::fmt::Display for Erro {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Linha {}, coluna {}: {}", self.linha, self.coluna, self.motivo)
    }
}

struct Leitor<'a> {
    b: &'a [u8],
    i: usize,
    nos: Vec<NoJson>,
    variaveis: bool,
}

type R<T> = Result<T, (usize, String)>;

impl Leitor<'_> {
    fn vazios(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.i += 1;
        }
    }

    fn veio(&self) -> String {
        match self.b.get(self.i) {
            None => "o texto acabou".into(),
            Some(_) => {
                let resto = &self.b[self.i..self.b.len().min(self.i + 4)];
                format!("veio {}", String::from_utf8_lossy(resto).chars().next().unwrap_or(' '))
            }
        }
    }

    fn erro<T>(&self, esperava: &str) -> R<T> {
        Err((self.i, format!("esperava {esperava}, {}", self.veio())))
    }

    fn texto(&mut self) -> R<Range<usize>> {
        let de = self.i;
        self.i += 1;
        loop {
            match self.b.get(self.i) {
                None => return Err((de, "este texto não fecha as aspas".into())),
                Some(b'"') => break,
                Some(b'\\') => {
                    let certo = match self.b.get(self.i + 1) {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => 2,
                        Some(b'u') if self.b.get(self.i + 2..self.i + 6).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) => 6,
                        _ => return Err((self.i, "barra invertida que não quer dizer nada em JSON".into())),
                    };
                    self.i += certo;
                }
                Some(0..=0x1f) => return Err((self.i, "quebra de linha ou tabulação dentro do texto, use \\n ou \\t".into())),
                Some(_) => self.i += 1,
            }
        }
        self.i += 1;
        Ok(de..self.i)
    }

    fn numero(&mut self) -> R<()> {
        let digitos = |s: &mut Self| {
            let de = s.i;
            while s.b.get(s.i).is_some_and(u8::is_ascii_digit) {
                s.i += 1;
            }
            s.i > de
        };
        self.i += usize::from(self.b[self.i] == b'-');
        let zero = self.b.get(self.i) == Some(&b'0');
        let de = self.i;
        if !digitos(self) {
            return self.erro("um número");
        }
        if zero && self.i > de + 1 {
            return Err((de, "número com zero na frente".into()));
        }
        if self.b.get(self.i) == Some(&b'.') {
            self.i += 1;
            if !digitos(self) {
                return self.erro("um dígito depois do ponto");
            }
        }
        if matches!(self.b.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            self.i += usize::from(matches!(self.b.get(self.i), Some(b'+' | b'-')));
            if !digitos(self) {
                return self.erro("um dígito no expoente");
            }
        }
        Ok(())
    }

    fn tudo(&mut self) -> R<()> {
        // Os grupos abertos. Sem recursão, para um JSON muito fundo não derrubar o app.
        let mut abertos: Vec<usize> = Vec::new();
        let mut chave = None;
        loop {
            self.vazios();
            let de = self.i;
            let (pai, lugar) = abertos.last().map_or((usize::MAX, 0), |p| (*p, self.nos[*p].filhos));
            let tipo = match self.b.get(self.i) {
                Some(b'{') if self.variaveis && self.b.get(self.i + 1) == Some(&b'{') => {
                    let Some(n) = self.b[self.i..].windows(2).position(|j| j == b"}}") else { return Err((de, "esta variável não fecha as chaves".into())) };
                    self.i += n + 2;
                    Tipo::Variavel
                }
                Some(b'{') => Tipo::Objeto,
                Some(b'[') => Tipo::Lista,
                Some(b'"') => {
                    self.texto()?;
                    Tipo::Texto
                }
                Some(b'-' | b'0'..=b'9') => {
                    self.numero()?;
                    Tipo::Numero
                }
                _ => {
                    let palavra = [("true", Tipo::Logico), ("false", Tipo::Logico), ("null", Tipo::Nulo)].into_iter().find(|(p, _)| self.b[self.i..].starts_with(p.as_bytes()));
                    let Some((p, t)) = palavra else {
                        let sobra = matches!(self.b.get(self.i), Some(b'}' | b']')) && self.b[..self.i].iter().rev().find(|b| !b.is_ascii_whitespace()) == Some(&b',');
                        return if sobra { Err((self.i, "vírgula sobrando antes daqui".into())) } else { self.erro("um valor") };
                    };
                    self.i += p.len();
                    t
                }
            };
            if let Some(p) = abertos.last() {
                self.nos[*p].filhos += 1;
            }
            let n = self.nos.len();
            self.nos.push(NoJson { tipo, nivel: abertos.len().min(u16::MAX as usize) as u16, chave: chave.take(), valor: de..self.i, pai, lugar, filhos: 0, fim: n + 1 });
            if matches!(tipo, Tipo::Objeto | Tipo::Lista) {
                self.i += 1;
                self.vazios();
                let fecha = if tipo == Tipo::Objeto { b'}' } else { b']' };
                if self.b.get(self.i) != Some(&fecha) {
                    abertos.push(n);
                    if tipo == Tipo::Objeto {
                        chave = Some(self.nome()?);
                    }
                    continue;
                }
                self.i += 1;
                self.nos[n].valor.end = self.i;
            }
            // Acabou um valor: vem vírgula, ou fecha um ou mais grupos.
            loop {
                self.vazios();
                let Some(p) = abertos.last().copied() else {
                    return if self.i == self.b.len() { Ok(()) } else { Err((self.i, format!("há texto depois do fim, {}", self.veio()))) };
                };
                let objeto = self.nos[p].tipo == Tipo::Objeto;
                match self.b.get(self.i) {
                    Some(b',') => {
                        self.i += 1;
                        if objeto {
                            self.vazios();
                            if self.b.get(self.i) == Some(&b'}') {
                                return Err((self.i, "vírgula sobrando antes daqui".into()));
                            }
                            chave = Some(self.nome()?);
                        }
                        break;
                    }
                    Some(c) if *c == if objeto { b'}' } else { b']' } => {
                        self.i += 1;
                        let fim = self.nos.len();
                        self.nos[p].valor.end = self.i;
                        self.nos[p].fim = fim;
                        abertos.pop();
                    }
                    _ => return self.erro(if objeto { "vírgula ou }" } else { "vírgula ou ]" }),
                }
            }
        }
    }

    fn nome(&mut self) -> R<Range<usize>> {
        self.vazios();
        if self.b.get(self.i) != Some(&b'"') {
            return self.erro("um nome entre aspas");
        }
        let r = self.texto()?;
        self.vazios();
        if self.b.get(self.i) != Some(&b':') {
            return self.erro("dois pontos");
        }
        self.i += 1;
        Ok(r)
    }
}

impl Json {
    pub fn ler(texto: impl Into<String>) -> Result<Self, Erro> {
        Self::com(texto.into(), false)
    }

    /// Aceita `{{nome}}` solto no lugar de um valor.
    pub fn ler_com_variaveis(texto: impl Into<String>) -> Result<Self, Erro> {
        Self::com(texto.into(), true)
    }

    fn com(texto: String, variaveis: bool) -> Result<Self, Erro> {
        let mut l = Leitor { b: texto.as_bytes(), i: 0, nos: Vec::new(), variaveis };
        match l.tudo() {
            Ok(()) => {
                let nos = l.nos;
                Ok(Self { texto, nos })
            }
            Err((lugar, motivo)) => {
                let mut c = lugar.min(texto.len());
                while !texto.is_char_boundary(c) {
                    c -= 1;
                }
                let antes = &texto[..c];
                let linha = antes.bytes().filter(|b| *b == b'\n').count() + 1;
                let coluna = antes.rsplit('\n').next().unwrap_or_default().chars().count() + 1;
                Err(Erro { lugar: c, linha, coluna, motivo })
            }
        }
    }

    pub fn trecho(&self, r: &Range<usize>) -> &str {
        &self.texto[r.clone()]
    }

    pub fn chave(&self, n: usize) -> Option<String> {
        self.nos[n].chave.as_ref().map(|r| sem_aspas(self.trecho(r)))
    }

    /// O valor para usar fora daqui: texto sem aspas, o resto como está escrito.
    pub fn valor(&self, n: usize) -> String {
        let t = self.trecho(&self.nos[n].valor);
        if self.nos[n].tipo == Tipo::Texto { sem_aspas(t) } else { t.to_owned() }
    }

    pub fn filhos(&self, n: usize) -> impl Iterator<Item = usize> + '_ {
        let fim = self.nos[n].fim;
        let mut i = n + 1;
        std::iter::from_fn(move || {
            (i < fim).then(|| {
                let este = i;
                i = self.nos[i].fim;
                este
            })
        })
    }

    pub fn arrumado(&self) -> String {
        self.escrever(0, true)
    }

    pub fn apertado(&self) -> String {
        self.escrever(0, false)
    }

    /// Um nó e tudo dentro dele, com recuo de dois espaços ou numa linha só.
    pub fn escrever(&self, raiz: usize, aberto: bool) -> String {
        let Some(r) = self.nos.get(raiz) else { return String::new() };
        let mut s = String::with_capacity(r.valor.len() * 3 / 2);
        let linha = |s: &mut String, nivel: usize| {
            if aberto {
                s.push('\n');
                s.extend(std::iter::repeat_n("  ", nivel));
            }
        };
        let base = r.nivel as usize;
        let mut abertos: Vec<usize> = Vec::new();
        for n in raiz..r.fim {
            let x = &self.nos[n];
            while abertos.last().is_some_and(|a| self.nos[*a].fim <= n) {
                let a = abertos.pop().unwrap();
                linha(&mut s, self.nos[a].nivel as usize - base);
                s.push(if self.nos[a].tipo == Tipo::Objeto { '}' } else { ']' });
            }
            if n != raiz {
                if x.lugar > 0 {
                    s.push(',');
                }
                linha(&mut s, x.nivel as usize - base);
                if let Some(c) = &x.chave {
                    s.push_str(self.trecho(c));
                    s.push_str(if aberto { ": " } else { ":" });
                }
            }
            match x.tipo {
                Tipo::Objeto | Tipo::Lista if x.filhos == 0 => s.push_str(if x.tipo == Tipo::Objeto { "{}" } else { "[]" }),
                Tipo::Objeto | Tipo::Lista => {
                    s.push(if x.tipo == Tipo::Objeto { '{' } else { '[' });
                    abertos.push(n);
                }
                _ => s.push_str(self.trecho(&x.valor)),
            }
        }
        while let Some(a) = abertos.pop() {
            linha(&mut s, self.nos[a].nivel as usize - base);
            s.push(if self.nos[a].tipo == Tipo::Objeto { '}' } else { ']' });
        }
        s
    }

    /// Onde o nó está, no jeito que [`Json::buscar`] entende.
    pub fn caminho(&self, n: usize) -> String {
        let mut v = Vec::new();
        let mut n = n;
        while let Some(x) = self.nos.get(n).filter(|x| x.pai != usize::MAX) {
            v.push(match self.chave(n) {
                Some(c) if !c.is_empty() && c.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '$' | '@')) => format!(".{c}"),
                Some(c) => format!("[\"{}\"]", c.replace('"', "\\\"")),
                None => format!("[{}]", x.lugar),
            });
            n = x.pai;
        }
        v.reverse();
        let t = v.concat();
        t.strip_prefix('.').map_or(t.clone(), str::to_owned)
    }

    /// Acha os nós de um caminho: `data.itens[0].nome`, `itens[-1]`, `itens[*].id`, `..id`,
    /// `["nome com espaço"]`. Um `$` no começo é aceito e não muda nada.
    pub fn buscar(&self, caminho: &str) -> Result<Vec<usize>, String> {
        let passos = passos(caminho)?;
        let mut v: Vec<usize> = if self.nos.is_empty() { Vec::new() } else { vec![0] };
        for p in passos {
            v = v
                .into_iter()
                .flat_map(|n| -> Vec<usize> {
                    match &p {
                        Passo::Nome(q) => self.filhos(n).filter(|f| self.chave(*f).as_deref() == Some(q)).collect(),
                        Passo::Todos => self.filhos(n).collect(),
                        Passo::Lugar(i) if self.nos[n].tipo == Tipo::Lista => {
                            let total = self.nos[n].filhos as i64;
                            let i = if *i < 0 { total + i } else { *i };
                            if (0..total).contains(&i) { self.filhos(n).nth(i as usize).into_iter().collect() } else { Vec::new() }
                        }
                        Passo::Lugar(i) => self.filhos(n).filter(|f| self.chave(*f) == Some(i.to_string())).collect(),
                        Passo::Fundo(q) => (n..self.nos[n].fim).filter(|f| self.chave(*f).as_deref() == Some(q)).collect(),
                    }
                })
                .collect();
        }
        Ok(v)
    }
}

enum Passo {
    Nome(String),
    Lugar(i64),
    Todos,
    Fundo(String),
}

fn passos(t: &str) -> Result<Vec<Passo>, String> {
    let t = t.trim();
    let mut r = t.strip_prefix('$').filter(|r| r.is_empty() || r.starts_with(['.', '['])).unwrap_or(t);
    let mut v = Vec::new();
    let nome = |r: &str| r.find(['.', '[']).unwrap_or(r.len());
    while !r.is_empty() {
        if let Some(d) = r.strip_prefix("..") {
            let n = nome(d);
            if n == 0 {
                return Err("falta o nome depois dos dois pontos".into());
            }
            v.push(Passo::Fundo(d[..n].into()));
            r = &d[n..];
        } else if let Some(d) = r.strip_prefix('[') {
            let aspas = d.chars().next().filter(|c| matches!(c, '"' | '\''));
            if let Some(a) = aspas {
                let fecho = format!("{a}]");
                let n = d[1..].find(&fecho).ok_or("falta fechar o colchete")?;
                v.push(Passo::Nome(d[1..=n].replace(&format!("\\{a}"), &a.to_string())));
                r = &d[n + 3..];
            } else {
                let n = d.find(']').ok_or("falta fechar o colchete")?;
                v.push(match d[..n].trim() {
                    "*" | "" => Passo::Todos,
                    x => Passo::Lugar(x.parse().map_err(|_| format!("{x} não é um lugar da lista"))?),
                });
                r = &d[n + 1..];
            }
        } else {
            let d = r.strip_prefix('.').unwrap_or(r);
            let n = nome(d);
            if n == 0 {
                return Err("falta um nome no caminho".into());
            }
            v.push(match &d[..n] {
                "*" => Passo::Todos,
                x => x.parse().map_or_else(|_| Passo::Nome(x.into()), Passo::Lugar),
            });
            r = &d[n..];
        }
    }
    Ok(v)
}

/// Um texto JSON com aspas vira o texto de verdade.
fn sem_aspas(t: &str) -> String {
    let dentro = t.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(t);
    if !dentro.contains('\\') {
        return dentro.to_owned();
    }
    serde_json::from_str(t).unwrap_or_else(|_| dentro.to_owned())
}

#[cfg(test)]
mod testes {
    use super::*;

    const T: &str = r#" {"id":12345678901234567890.10,"a b":[1,-0.5e+3,{"nome":"jo\u00e3o","nome":"dois"},[]],"x":{},"n":null,"ok":true,"t":"l\n"} "#;

    #[test]
    fn arruma_sem_mudar_nada() {
        let j = Json::ler(T).unwrap();
        assert_eq!(
            j.arrumado(),
            "{\n  \"id\": 12345678901234567890.10,\n  \"a b\": [\n    1,\n    -0.5e+3,\n    {\n      \"nome\": \"jo\\u00e3o\",\n      \"nome\": \"dois\"\n    },\n    []\n  ],\n  \"x\": {},\n  \"n\": null,\n  \"ok\": true,\n  \"t\": \"l\\n\"\n}"
        );
        assert_eq!(j.apertado(), T.trim());
        assert_eq!(Json::ler(j.arrumado()).unwrap().apertado(), T.trim());
        assert_eq!(Json::ler("\"só\"").unwrap().valor(0), "só");
    }

    #[test]
    fn caminhos() {
        let j = Json::ler(T).unwrap();
        let v = |c: &str| j.buscar(c).unwrap().into_iter().map(|n| j.valor(n)).collect::<Vec<_>>();
        assert_eq!(v("id"), ["12345678901234567890.10"]);
        assert_eq!(v("$[\"a b\"][2].nome"), ["joão", "dois"]);
        assert_eq!(v("a b[-1]"), ["[]"]);
        assert_eq!(v("a b.1"), ["-0.5e+3"]);
        assert_eq!(v("..nome").len(), 2);
        assert_eq!(v("a b[*]").len(), 4);
        assert!(v("nada.x").is_empty() && j.buscar("a[").is_err() && j.buscar("a..").is_err());
        for n in 0..j.nos.len() {
            assert!(j.buscar(&j.caminho(n)).unwrap().contains(&n), "{}", j.caminho(n));
        }
    }

    #[test]
    fn erros_com_lugar() {
        for (t, linha, coluna, parte) in [
            ("{\n  \"a\": 1,\n}", 3, 1, "vírgula sobrando"),
            ("[1,]", 1, 4, "vírgula sobrando"),
            ("{\"a\" 1}", 1, 6, "dois pontos"),
            ("{a: 1}", 1, 2, "aspas"),
            ("[1 2]", 1, 4, "vírgula ou ]"),
            ("\"ç\" x", 1, 5, "depois do fim"),
            ("", 1, 1, "acabou"),
            ("[01]", 1, 2, "zero na frente"),
            ("\"abc", 1, 1, "não fecha"),
            ("{\"a\": {{x}}}", 1, 8, "aspas"),
        ] {
            let e = Json::ler(t).unwrap_err();
            assert!((e.linha, e.coluna) == (linha, coluna) && e.motivo.contains(parte), "{t}: {e}");
        }
        assert_eq!(Json::ler_com_variaveis("{\"a\":{{ x }},\"b\":[{{y}}]}").unwrap().arrumado(), "{\n  \"a\": {{ x }},\n  \"b\": [\n    {{y}}\n  ]\n}");
        let fundo = "[".repeat(200_000) + &"]".repeat(200_000);
        assert_eq!(Json::ler(fundo.clone()).unwrap().apertado(), fundo);
    }
}
