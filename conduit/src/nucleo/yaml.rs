//! Leitor e escritor de YAML. O escritor sai igual, byte a byte, ao do Conduit 1, para abrir e
//! salvar um workspace antigo não encher o git de mudança que ninguém fez.
use serde_json::{Map, Number, Value};
use std::{collections::HashMap, fmt};

pub type Mapa = Map<String, Value>;

const LARGURA: usize = 100;

// ---- escrita ----

/// Escreve um mapa em bloco, com as chaves na ordem em que estão.
pub fn escrever(mapa: &Mapa) -> String {
    let mut e = Escritor::default();
    if mapa.is_empty() {
        return "{}\n".into();
    }
    e.mapa(mapa, 0);
    e.fim_de_linha();
    if e.aberto {
        e.saida.push_str("...\n");
    }
    e.saida
}

#[derive(Default)]
struct Escritor {
    saida: String,
    coluna: usize,
    /// A linha só tem recuo e marcas de lista até aqui.
    recuando: bool,
    /// Acabou num bloco que guarda as linhas vazias do fim.
    aberto: bool,
}

struct Analise {
    simples: bool,
    aspas: bool,
    bloco: bool,
    linhas: bool,
}

fn quebra(c: char) -> bool {
    matches!(c, '\n' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

fn analisar(t: &str) -> Analise {
    if t.is_empty() {
        return Analise { simples: true, aspas: true, bloco: false, linhas: false };
    }
    let v: Vec<char> = t.chars().collect();
    let branco = |c: Option<&char>| c.is_none_or(|c| matches!(c, '\0' | ' ' | '\t' | '\r') || quebra(*c));
    let (mut marca, mut linhas, mut especial) = (t.starts_with("---") || t.starts_with("..."), false, false);
    let (mut quebra_espaco, mut espaco_quebra) = (false, false);
    let mut antes = '\0';
    for (i, &c) in v.iter().enumerate() {
        let depois = branco(v.get(i + 1));
        if i == 0 {
            marca |= "#,[]{}&*!|>'\"%@`".contains(c) || (matches!(c, '?' | ':' | '-') && depois);
        } else {
            marca |= (c == ':' && depois) || (c == '#' && branco(Some(&antes)));
        }
        linhas |= quebra(c);
        let comum = c == '\n' || (' '..='~').contains(&c);
        let letra = c == '\u{85}' || ('\u{a0}'..='\u{d7ff}').contains(&c) || ('\u{e000}'..='\u{fffd}').contains(&c) || ('\u{10000}'..'\u{10ffff}').contains(&c);
        // As quebras raras do Unicode vão entre aspas duplas, o único jeito de voltarem iguais.
        especial |= !comum && (!letra || c == '\u{feff}' || quebra(c));
        quebra_espaco |= c == ' ' && i > 0 && quebra(antes);
        espaco_quebra |= quebra(c) && i > 0 && antes == ' ';
        antes = c;
    }
    let (primeiro, ultimo) = (v[0], v[v.len() - 1]);
    let pontas = primeiro == ' ' || quebra(primeiro) || ultimo == ' ' || quebra(ultimo);
    let ruim = espaco_quebra || especial;
    Analise { simples: !(pontas || quebra_espaco || ruim || linhas || marca), aspas: !(quebra_espaco || ruim), bloco: !(ultimo == ' ' || ruim), linhas }
}

/// O que o YAML 1.1 leria como outra coisa que não texto, se viesse sem aspas.
fn parece_outro(t: &str) -> bool {
    use std::sync::OnceLock;
    static R: OnceLock<regex::Regex> = OnceLock::new();
    let r = R.get_or_init(|| {
        regex::Regex::new(concat!(
            r"^(?:yes|Yes|YES|no|No|NO|true|True|TRUE|false|False|FALSE|on|On|ON|off|Off|OFF|~|null|Null|NULL||<<|=",
            r"|[-+]?[0-9][0-9_]*\.[0-9_]*(?:[eE][-+][0-9]+)?|\.[0-9][0-9_]*(?:[eE][-+][0-9]+)?",
            r"|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN)",
            r"|[-+]?0b[0-1_]+|[-+]?0[0-7_]+|[-+]?(?:0|[1-9][0-9_]*)|[-+]?0x[0-9a-fA-F_]+|[-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+",
            r"|[0-9]{4}-[0-9]{2}-[0-9]{2}",
            r"|[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}(?:[Tt]|[ \t]+)[0-9]{1,2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]*)?(?:[ \t]*(?:Z|[-+][0-9]{1,2}(?::[0-9]{2})?))?)$"
        ))
        .unwrap()
    });
    !t.contains('\n') && r.is_match(t)
}

impl Escritor {
    fn por(&mut self, t: &str) {
        self.saida.push_str(t);
        self.coluna += t.chars().count();
        self.recuando = false;
        self.aberto = false;
    }

    fn fim_de_linha(&mut self) {
        if self.coluna > 0 {
            self.saida.push('\n');
            self.coluna = 0;
        }
    }

    fn recuo(&mut self, n: usize) {
        self.fim_de_linha();
        self.saida.extend(std::iter::repeat_n(' ', n));
        self.coluna = n;
        self.recuando = true;
    }

    fn mapa(&mut self, m: &Mapa, recuo: usize) {
        for (i, (chave, valor)) in m.iter().enumerate() {
            // O primeiro par de um mapa dentro de uma lista fica na linha do traço.
            if i > 0 || !self.recuando {
                self.recuo(recuo);
            }
            self.escalar(chave, recuo + 2, true, false);
            self.por(":");
            match valor {
                Value::Object(f) if !f.is_empty() => self.mapa(f, recuo + 2),
                Value::Array(f) if !f.is_empty() => self.lista(f, recuo),
                _ => self.valor(valor, recuo + 2),
            }
        }
    }

    fn lista(&mut self, v: &[Value], recuo: usize) {
        for (i, valor) in v.iter().enumerate() {
            if i > 0 || !self.recuando {
                self.recuo(recuo);
            }
            self.por("-");
            match valor {
                Value::Object(f) if !f.is_empty() => {
                    self.por(" ");
                    self.recuando = true;
                    self.mapa(f, recuo + 2);
                }
                Value::Array(f) if !f.is_empty() => {
                    self.por(" ");
                    self.recuando = true;
                    self.lista(f, recuo + 2);
                }
                _ => self.valor(valor, recuo + 2),
            }
        }
    }

    /// Um valor que cabe na linha, com o espaço que vem antes dele.
    fn valor(&mut self, v: &Value, recuo: usize) {
        match v {
            Value::Null => self.por(" null"),
            Value::Bool(b) => self.por(if *b { " true" } else { " false" }),
            Value::Number(n) => self.por(&format!(" {}", numero(n))),
            Value::Array(_) => self.por(" []"),
            Value::Object(_) => self.por(" {}"),
            Value::String(s) => self.escalar(s, recuo, false, true),
        }
    }

    fn escalar(&mut self, t: &str, recuo: usize, chave: bool, espaco: bool) {
        let a = analisar(t);
        let em_bloco = t.contains('\n') && !chave && a.bloco;
        if em_bloco {
            return self.literal(t, recuo);
        }
        if espaco {
            self.por(" ");
        }
        if a.simples && !parece_outro(t) && !(chave && t.is_empty()) {
            self.corrido(t, recuo, !chave);
        } else if a.aspas && !(chave && a.linhas) && !t.contains('\n') {
            self.por("'");
            self.entre_aspas(t, recuo, !chave);
            self.por("'");
        } else {
            self.duplas(t, recuo, !chave);
        }
    }

    fn literal(&mut self, t: &str, recuo: usize) {
        self.por(" |");
        let mut finais = t.chars().rev();
        let (ultimo, penultimo) = (finais.next().unwrap(), finais.next());
        if t.starts_with(|c| c == ' ' || quebra(c)) {
            self.por("2");
        }
        if !quebra(ultimo) {
            self.por("-");
        } else if penultimo.is_none_or(quebra) {
            self.por("+");
        }
        self.fim_de_linha();
        self.aberto = quebra(ultimo) && penultimo.is_none_or(quebra);
        let corpo = t.strip_suffix('\n').unwrap_or(t);
        for linha in corpo.split('\n') {
            if !linha.is_empty() {
                self.saida.extend(std::iter::repeat_n(' ', recuo));
                self.saida.push_str(linha);
            }
            self.saida.push('\n');
        }
        self.coluna = 0;
    }

    /// Texto sem aspas, dobrado num espaço quando a linha passa da largura.
    fn corrido(&mut self, t: &str, recuo: usize, dobrar: bool) {
        for (i, (espacos, palavra)) in pedacos(t).enumerate() {
            if espacos == 1 && dobrar && i > 0 && self.coluna > LARGURA {
                self.recuo(recuo);
            } else {
                self.por(&" ".repeat(espacos));
            }
            self.por(palavra);
        }
    }

    fn entre_aspas(&mut self, t: &str, recuo: usize, dobrar: bool) {
        let total = t.len();
        let mut lidos = 0;
        for (espacos, palavra) in pedacos(t) {
            let meio = lidos > 0 && lidos + espacos < total;
            if espacos == 1 && dobrar && meio && self.coluna > LARGURA {
                self.recuo(recuo);
            } else {
                self.por(&" ".repeat(espacos));
            }
            self.por(&palavra.replace('\'', "''"));
            lidos += espacos + palavra.len();
        }
    }

    fn duplas(&mut self, t: &str, recuo: usize, dobrar: bool) {
        self.por("\"");
        let v: Vec<char> = t.chars().collect();
        let (mut de, mut ate) = (0, 0);
        while ate <= v.len() {
            let c = v.get(ate).copied();
            let direto = c.is_some_and(|c| {
                !matches!(c, '"' | '\\' | '\u{85}' | '\u{2028}' | '\u{2029}' | '\u{feff}')
                    && ((' '..='~').contains(&c) || ('\u{a0}'..='\u{d7ff}').contains(&c) || ('\u{e000}'..='\u{fffd}').contains(&c))
            });
            if !direto {
                if de < ate {
                    self.por(&v[de..ate].iter().collect::<String>());
                    de = ate;
                }
                if let Some(c) = c {
                    let fuga = match c {
                        '\0' => "\\0".into(),
                        '\u{7}' => "\\a".into(),
                        '\u{8}' => "\\b".into(),
                        '\t' => "\\t".into(),
                        '\n' => "\\n".into(),
                        '\u{b}' => "\\v".into(),
                        '\u{c}' => "\\f".into(),
                        '\r' => "\\r".into(),
                        '\u{1b}' => "\\e".into(),
                        '"' => "\\\"".into(),
                        '\\' => "\\\\".into(),
                        '\u{85}' => "\\N".into(),
                        '\u{2028}' => "\\L".into(),
                        '\u{2029}' => "\\P".into(),
                        c if (c as u32) < 0x100 => format!("\\x{:02X}", c as u32),
                        c if (c as u32) < 0x10000 => format!("\\u{:04X}", c as u32),
                        c => format!("\\U{:08X}", c as u32),
                    };
                    self.por(&fuga);
                    de = ate + 1;
                }
            }
            if ate > 0 && ate + 1 < v.len() && (c == Some(' ') || de >= ate) && dobrar && self.coluna + ate + 1 > LARGURA + de + 1 {
                let mut parte: String = v[de.min(ate)..ate].iter().collect();
                parte.push('\\');
                de = de.max(ate);
                self.por(&parte);
                self.recuo(recuo);
                if v[de] == ' ' {
                    self.por("\\");
                }
            }
            ate += 1;
        }
        self.por("\"");
    }
}

/// Quebra em pares de espaços e a palavra que vem depois deles.
fn pedacos(t: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut resto = t;
    std::iter::from_fn(move || {
        if resto.is_empty() {
            return None;
        }
        let sem = resto.trim_start_matches(' ');
        let espacos = resto.len() - sem.len();
        let fim = sem.find(' ').unwrap_or(sem.len());
        resto = &sem[fim..];
        Some((espacos, &sem[..fim]))
    })
}

/// Como o Python escreve o número, que é como ele está nos arquivos antigos.
fn numero(n: &Number) -> String {
    let t = n.to_string();
    let Some((base, expoente)) = t.split_once('e') else { return t };
    let e: i32 = expoente.parse().unwrap_or(0);
    let base = if base.contains('.') { base.to_owned() } else { format!("{base}.0") };
    format!("{base}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
}

// ---- leitura ----

#[derive(Debug, Clone, PartialEq)]
pub struct Erro {
    pub linha: usize,
    pub motivo: String,
}

impl fmt::Display for Erro {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "linha {}: {}", self.linha, self.motivo)
    }
}
impl std::error::Error for Erro {}

type Res<T> = Result<T, Erro>;

pub fn ler(texto: &str) -> Res<Value> {
    let texto = texto.trim_start_matches('\u{feff}');
    let mut l = Leitor { v: texto.chars().collect(), i: 0, linha: 1, inicio: 0, ancoras: HashMap::new(), fundo: 0 };
    l.pular()?;
    while l.aqui() == Some('%') && l.coluna() == 0 {
        l.ate_o_fim_da_linha();
        l.pular()?;
    }
    if l.comeca("---") {
        l.andar(3);
        l.pular()?;
    }
    if l.fim_do_documento() {
        return Ok(Value::Null);
    }
    let v = l.no(-1, false)?;
    l.pular()?;
    if !l.fim_do_documento() {
        return l.erro("não entendi o que vem depois do valor");
    }
    Ok(v)
}

struct Leitor {
    v: Vec<char>,
    i: usize,
    linha: usize,
    inicio: usize,
    ancoras: HashMap<String, Value>,
    fundo: usize,
}

impl Leitor {
    fn aqui(&self) -> Option<char> {
        self.v.get(self.i).copied()
    }
    fn em(&self, n: usize) -> Option<char> {
        self.v.get(self.i + n).copied()
    }
    fn coluna(&self) -> usize {
        self.i - self.inicio
    }
    fn erro<T>(&self, motivo: &str) -> Res<T> {
        Err(Erro { linha: self.linha, motivo: motivo.into() })
    }
    fn andar(&mut self, n: usize) {
        for _ in 0..n {
            if self.aqui() == Some('\n') {
                self.linha += 1;
                self.inicio = self.i + 1;
            }
            self.i += 1;
        }
    }
    fn comeca(&self, marca: &str) -> bool {
        self.coluna() == 0 && marca.chars().enumerate().all(|(n, c)| self.em(n) == Some(c)) && branco(self.em(marca.len()))
    }
    fn fim_do_documento(&self) -> bool {
        self.aqui().is_none() || self.comeca("---") || self.comeca("...")
    }
    fn ate_o_fim_da_linha(&mut self) {
        while self.aqui().is_some_and(|c| c != '\n') {
            self.i += 1;
        }
    }
    /// Espaços, linhas vazias e comentários.
    fn pular(&mut self) -> Res<()> {
        loop {
            match self.aqui() {
                Some(' ' | '\r' | '\n') => self.andar(1),
                Some('\t') => {
                    if self.v[self.inicio..self.i].iter().all(|c| *c == ' ') && !self.v[self.i..].iter().take_while(|c| **c != '\n').all(|c| VAZIOS.contains(c)) {
                        return self.erro("tabulação no recuo, use espaços");
                    }
                    self.andar(1);
                }
                Some('#') if self.i == 0 || branco(self.v.get(self.i - 1).copied()) => self.ate_o_fim_da_linha(),
                _ => return Ok(()),
            }
        }
    }
    fn espacos(&mut self) {
        while matches!(self.aqui(), Some(' ' | '\t' | '\r')) {
            self.i += 1;
        }
    }

    /// Um valor qualquer, com recuo maior que `pai`. `na_linha` é o que vem depois de `chave:`.
    fn no(&mut self, pai: isize, na_linha: bool) -> Res<Value> {
        self.fundo += 1;
        if self.fundo > 200 {
            return self.erro("níveis demais um dentro do outro");
        }
        let v = self.no_de_fato(pai, na_linha);
        self.fundo -= 1;
        v
    }

    fn no_de_fato(&mut self, pai: isize, na_linha: bool) -> Res<Value> {
        let (mut ancora, mut tipo) = (None, String::new());
        let linha = self.linha;
        loop {
            match self.aqui() {
                Some('&') => ancora = Some(self.nome()),
                Some('!') => tipo = self.nome(),
                _ => break,
            }
            self.espacos();
            if matches!(self.aqui(), None | Some('\n' | '#')) {
                self.pular()?;
                break;
            }
        }
        let texto = tipo == "!str" || tipo == "str";
        let nova = self.linha != linha || !na_linha;
        let coluna = self.coluna() as isize;
        let lista = self.aqui() == Some('-') && branco(self.em(1));
        // Uma lista dentro de um mapa pode ficar no mesmo recuo da chave.
        let dentro = coluna > pai || (lista && coluna == pai && self.linha != linha);
        let v = if self.aqui().is_none() || (nova && !dentro) || (nova && self.fim_do_documento()) {
            if texto { Value::String(String::new()) } else { Value::Null }
        } else {
            match self.aqui().unwrap() {
                '*' if !self.e_chave() => {
                    let nome = self.nome();
                    match self.ancoras.get(&nome) {
                        Some(v) => v.clone(),
                        None => return self.erro(&format!("a âncora {nome} não existe")),
                    }
                }
                '|' | '>' => Value::String(self.bloco(pai)?),
                _ if lista && (nova || !na_linha) => self.lista(coluna)?,
                '?' if branco(self.em(1)) => self.mapa(coluna)?,
                _ if self.e_chave() => {
                    if !nova {
                        return self.erro("dois pontos sobrando, ponha o valor entre aspas");
                    }
                    self.mapa(coluna)?
                }
                '[' | '{' => self.fluxo()?,
                '"' => Value::String(self.aspas_duplas()?),
                '\'' => Value::String(self.aspas_simples()?),
                '@' | '`' | '%' => return self.erro("este sinal não pode começar um valor sem aspas"),
                _ => {
                    let t = self.corrido(pai, false)?;
                    if texto { Value::String(t) } else { tipado(t) }
                }
            }
        };
        let v = com_tipo(&tipo, v);
        if let Some(a) = ancora {
            self.ancoras.insert(a, v.clone());
        }
        Ok(v)
    }

    /// Lê `&nome`, `*nome` ou `!marca`, sem o sinal da frente.
    fn nome(&mut self) -> String {
        self.i += 1;
        let de = self.i;
        while self.aqui().is_some_and(|c| !VAZIOS.contains(&c) && !matches!(c, ',' | '[' | ']' | '{' | '}')) {
            self.i += 1;
        }
        self.v[de..self.i].iter().collect()
    }

    /// Se nesta linha há uma chave seguida de dois pontos.
    fn e_chave(&self) -> bool {
        let mut n = self.i;
        let em = |n: usize| self.v.get(n).copied();
        match em(n) {
            Some(q @ ('"' | '\'')) => {
                n += 1;
                loop {
                    match em(n) {
                        None | Some('\n') => return false,
                        Some('\\') if q == '"' => n += 2,
                        Some(c) if c == q && q == '\'' && em(n + 1) == Some('\'') => n += 2,
                        Some(c) if c == q => break,
                        _ => n += 1,
                    }
                }
                n += 1;
                while matches!(em(n), Some(' ' | '\t')) {
                    n += 1;
                }
                em(n) == Some(':') && branco(em(n + 1))
            }
            Some('[' | '{' | '#' | '|' | '>') => {
                // Só um mapa ou lista em linha pode ser chave, e ninguém escreve isso aqui.
                false
            }
            _ => loop {
                match em(n) {
                    None | Some('\n') => return false,
                    Some('#') if n > 0 && branco(em(n - 1)) => return false,
                    Some(':') if branco(em(n + 1)) => return true,
                    _ => n += 1,
                }
            },
        }
    }

    fn chave(&mut self) -> Res<String> {
        while matches!(self.aqui(), Some('&' | '!')) {
            self.nome();
            self.espacos();
        }
        let t = match self.aqui() {
            Some('"') => self.aspas_duplas()?,
            Some('\'') => self.aspas_simples()?,
            Some('*') => {
                let n = self.nome();
                texto_de(self.ancoras.get(n.trim_end_matches(':')).unwrap_or(&Value::Null))
            }
            _ => {
                let de = self.i;
                while !(self.aqui() == Some(':') && branco(self.em(1))) {
                    if matches!(self.aqui(), None | Some('\n')) {
                        return self.erro("faltou dois pontos depois da chave");
                    }
                    self.i += 1;
                }
                self.v[de..self.i].iter().collect::<String>().trim_end_matches(VAZIOS).to_owned()
            }
        };
        self.espacos();
        Ok(t)
    }

    fn mapa(&mut self, coluna: isize) -> Res<Value> {
        let mut m = Mapa::new();
        let mut juntar = Vec::new();
        loop {
            let chave = if self.aqui() == Some('?') && branco(self.em(1)) {
                self.andar(1);
                self.espacos();
                let v = self.no(coluna, false)?;
                self.pular()?;
                texto_de(&v)
            } else if self.e_chave() {
                self.chave()?
            } else {
                return self.erro("esperava uma chave com dois pontos");
            };
            let valor = if self.aqui() == Some(':') && branco(self.em(1)) {
                self.andar(1);
                self.espacos();
                if matches!(self.aqui(), None | Some('\n' | '#')) {
                    self.pular()?;
                    if (self.coluna() as isize) < coluna || self.aqui().is_none() {
                        Value::Null
                    } else {
                        self.no_de_baixo(coluna)?
                    }
                } else {
                    self.no(coluna, true)?
                }
            } else {
                Value::Null
            };
            if chave == "<<" { juntar.push(valor) } else { drop(m.insert(chave, valor)) }
            self.pular()?;
            if self.fim_do_documento() || (self.coluna() as isize) < coluna {
                break;
            }
            if self.coluna() as isize != coluna {
                return self.erro("o recuo não bate com as linhas de cima");
            }
        }
        for v in juntar {
            let partes = match v {
                Value::Array(v) => v,
                v => vec![v],
            };
            for (k, v) in partes.into_iter().filter_map(|p| if let Value::Object(o) = p { Some(o) } else { None }).flatten() {
                m.entry(k).or_insert(v);
            }
        }
        Ok(Value::Object(m))
    }

    /// O valor que começa numa linha abaixo da chave.
    fn no_de_baixo(&mut self, coluna: isize) -> Res<Value> {
        let aqui = self.coluna() as isize;
        let lista = self.aqui() == Some('-') && branco(self.em(1));
        if aqui > coluna {
            self.no(coluna, false)
        } else if lista && aqui == coluna && !self.fim_do_documento() {
            self.lista(coluna)
        } else {
            Ok(Value::Null)
        }
    }

    fn lista(&mut self, coluna: isize) -> Res<Value> {
        let mut v = Vec::new();
        while self.aqui() == Some('-') && branco(self.em(1)) && self.coluna() as isize == coluna && !self.fim_do_documento() {
            self.andar(1);
            self.espacos();
            if matches!(self.aqui(), None | Some('\n' | '#')) {
                self.pular()?;
                let fundo = self.coluna() as isize > coluna && !self.fim_do_documento();
                v.push(if fundo { self.no(coluna, false)? } else { Value::Null });
            } else {
                v.push(self.no(coluna, false)?);
            }
            self.pular()?;
        }
        if !self.fim_do_documento() && self.coluna() as isize > coluna {
            return self.erro("o recuo não bate com as linhas de cima");
        }
        Ok(Value::Array(v))
    }

    fn fluxo(&mut self) -> Res<Value> {
        self.fundo += 1;
        if self.fundo > 200 {
            return self.erro("níveis demais um dentro do outro");
        }
        let abre = self.aqui().unwrap();
        self.andar(1);
        let (mut lista, mut mapa) = (Vec::new(), Mapa::new());
        let fecha = if abre == '[' { ']' } else { '}' };
        loop {
            self.pular()?;
            match self.aqui() {
                None => return self.erro("faltou fechar o colchete ou a chave"),
                Some(c) if c == fecha => {
                    self.andar(1);
                    break;
                }
                Some(',') => {
                    self.andar(1);
                    continue;
                }
                _ => {}
            }
            let entre_aspas = matches!(self.aqui(), Some('"' | '\''));
            let v = self.item_do_fluxo()?;
            self.pular()?;
            let par = self.aqui() == Some(':') && (entre_aspas || branco(self.em(1)) || matches!(self.em(1), Some(',' | ']' | '}' | '[' | '{')));
            if par {
                self.andar(1);
                self.pular()?;
                let valor = if matches!(self.aqui(), Some(',' | ']' | '}')) { Value::Null } else { self.item_do_fluxo()? };
                if abre == '{' {
                    mapa.insert(texto_de(&v), valor);
                } else {
                    lista.push(Value::Object(Mapa::from_iter([(texto_de(&v), valor)])));
                }
            } else if abre == '{' {
                mapa.insert(texto_de(&v), Value::Null);
            } else {
                lista.push(v);
            }
            self.pular()?;
            if !matches!(self.aqui(), Some(c) if c == ',' || c == fecha) {
                return self.erro("esperava vírgula ou o fim da lista");
            }
        }
        self.fundo -= 1;
        Ok(if abre == '[' { Value::Array(lista) } else { Value::Object(mapa) })
    }

    fn item_do_fluxo(&mut self) -> Res<Value> {
        let (mut ancora, mut tipo) = (None, String::new());
        while matches!(self.aqui(), Some('&' | '!')) {
            let e_ancora = self.aqui() == Some('&');
            let n = self.nome();
            if e_ancora {
                ancora = Some(n);
            } else {
                tipo = n;
            }
            self.pular()?;
        }
        let v = match self.aqui() {
            Some('[' | '{') => self.fluxo()?,
            Some('"') => Value::String(self.aspas_duplas()?),
            Some('\'') => Value::String(self.aspas_simples()?),
            Some('*') => {
                let n = self.nome();
                self.ancoras.get(&n).cloned().unwrap_or(Value::Null)
            }
            _ => {
                let t = self.corrido(-1, true)?;
                if tipo == "!str" { Value::String(t) } else { tipado(t) }
            }
        };
        let v = com_tipo(&tipo, v);
        if let Some(a) = ancora {
            self.ancoras.insert(a, v.clone());
        }
        Ok(v)
    }

    /// Texto sem aspas, que pode continuar em linhas mais recuadas que `pai`.
    fn corrido(&mut self, pai: isize, fluxo: bool) -> Res<String> {
        let mut saida = String::new();
        loop {
            let de = self.i;
            while let Some(c) = self.aqui() {
                let fim = match c {
                    '\n' => true,
                    ':' => branco(self.em(1)) || (fluxo && matches!(self.em(1), Some(',' | '[' | ']' | '{' | '}'))),
                    '#' => self.i > de && branco(self.v.get(self.i - 1).copied()),
                    ',' | '[' | ']' | '{' | '}' => fluxo,
                    _ => false,
                };
                if fim {
                    break;
                }
                self.i += 1;
            }
            let parte: String = self.v[de..self.i].iter().collect();
            saida.push_str(parte.trim_end_matches(VAZIOS));
            if self.aqui() != Some('\n') {
                if self.aqui() == Some(':') && !fluxo {
                    return self.erro("dois pontos sobrando, ponha o valor entre aspas");
                }
                return Ok(saida);
            }
            // A próxima linha com texto continua este valor se estiver mais recuada.
            let (guarda, linha, inicio) = (self.i, self.linha, self.inicio);
            let mut vazias = 0;
            loop {
                self.andar(1);
                while matches!(self.aqui(), Some(' ' | '\t' | '\r')) {
                    self.i += 1;
                }
                if self.aqui() != Some('\n') {
                    break;
                }
                vazias += 1;
            }
            let segue = self.aqui().is_some_and(|c| c != '#') && self.coluna() as isize > pai && !self.fim_do_documento() && (fluxo || !self.e_chave());
            if !segue {
                (self.i, self.linha, self.inicio) = (guarda, linha, inicio);
                return Ok(saida);
            }
            saida.push_str(&if vazias == 0 { " ".to_owned() } else { "\n".repeat(vazias) });
        }
    }

    fn aspas_simples(&mut self) -> Res<String> {
        self.andar(1);
        let mut s = String::new();
        loop {
            match self.aqui() {
                None => return self.erro("faltou fechar a aspa"),
                Some('\'') if self.em(1) == Some('\'') => {
                    s.push('\'');
                    self.andar(2);
                }
                Some('\'') => {
                    self.andar(1);
                    return Ok(s);
                }
                Some('\n') => self.dobra(&mut s),
                Some(c) => {
                    s.push(c);
                    self.andar(1);
                }
            }
        }
    }

    /// Uma quebra dentro de aspas vira espaço, e linhas vazias viram quebras de verdade.
    fn dobra(&mut self, s: &mut String) {
        s.truncate(s.trim_end_matches([' ', '\t', '\r']).len());
        let mut quebras = 0;
        while matches!(self.aqui(), Some(' ' | '\t' | '\r' | '\n')) {
            quebras += usize::from(self.aqui() == Some('\n'));
            self.andar(1);
        }
        s.push_str(&if quebras == 1 { " ".to_owned() } else { "\n".repeat(quebras - 1) });
    }

    fn aspas_duplas(&mut self) -> Res<String> {
        self.andar(1);
        let mut s = String::new();
        // O que veio de uma fuga não some na dobra da linha.
        let mut firme = 0;
        loop {
            match self.aqui() {
                None => return self.erro("faltou fechar as aspas"),
                Some('"') => {
                    self.andar(1);
                    return Ok(s);
                }
                Some('\n') => {
                    let mut cauda = s.split_off(firme);
                    self.dobra(&mut cauda);
                    s.push_str(&cauda);
                }
                Some('\\') => {
                    let c = self.em(1);
                    self.andar(2);
                    let codigo = |n: usize, l: &mut Self| -> Res<char> {
                        let t: String = l.v.iter().skip(l.i).take(n).collect();
                        l.andar(n);
                        u32::from_str_radix(&t, 16).ok().filter(|_| t.len() == n).map_or_else(|| l.erro("código de letra inválido"), |u| Ok(char::from_u32(u).unwrap_or('\u{fffd}')))
                    };
                    match c {
                        Some('\n') => {
                            while matches!(self.aqui(), Some(' ' | '\t')) {
                                self.andar(1);
                            }
                        }
                        Some('\r') if self.aqui() == Some('\n') => {
                            self.andar(1);
                            self.espacos();
                        }
                        Some('0') => s.push('\0'),
                        Some('a') => s.push('\u{7}'),
                        Some('b') => s.push('\u{8}'),
                        Some('t' | '\t') => s.push('\t'),
                        Some('n') => s.push('\n'),
                        Some('v') => s.push('\u{b}'),
                        Some('f') => s.push('\u{c}'),
                        Some('r') => s.push('\r'),
                        Some('e') => s.push('\u{1b}'),
                        Some('N') => s.push('\u{85}'),
                        Some('_') => s.push('\u{a0}'),
                        Some('L') => s.push('\u{2028}'),
                        Some('P') => s.push('\u{2029}'),
                        Some('x') => s.push(codigo(2, self)?),
                        Some('u') => s.push(codigo(4, self)?),
                        Some('U') => s.push(codigo(8, self)?),
                        Some(c @ ('"' | '\\' | '/' | ' ')) => s.push(c),
                        _ => return self.erro("barra invertida seguida de letra desconhecida"),
                    }
                    firme = s.len();
                }
                Some(c) => {
                    s.push(c);
                    self.andar(1);
                }
            }
        }
    }

    /// Texto em bloco, com `|` ou `>`.
    fn bloco(&mut self, pai: isize) -> Res<String> {
        let dobrado = self.aqui() == Some('>');
        self.andar(1);
        let (mut recuo, mut fim) = (None, ' ');
        while let Some(c) = self.aqui().filter(|c| c.is_ascii_digit() || matches!(c, '+' | '-')) {
            if let Some(n) = c.to_digit(10) {
                recuo = Some((pai.max(0) as usize) + n as usize);
            } else {
                fim = c;
            }
            self.andar(1);
        }
        self.espacos();
        if self.aqui() == Some('#') {
            self.ate_o_fim_da_linha();
        }
        if self.aqui().is_some_and(|c| c != '\n') {
            return self.erro("texto na mesma linha do sinal de bloco");
        }
        self.andar(1);
        let mut linhas: Vec<String> = Vec::new();
        while self.aqui().is_some() {
            let de = self.i;
            let mut n = 0;
            while self.em(n) == Some(' ') && recuo.is_none_or(|r| n < r) {
                n += 1;
            }
            let vazia = matches!(self.em(n), None | Some('\n')) || (self.em(n) == Some('\r') && matches!(self.em(n + 1), None | Some('\n')));
            if !vazia {
                let minimo = *recuo.get_or_insert(n);
                if n < minimo || (n as isize) <= pai {
                    break;
                }
            }
            self.i += n;
            self.ate_o_fim_da_linha();
            let linha: String = if vazia { String::new() } else { self.v[de + n..self.i].iter().collect() };
            linhas.push(linha.trim_end_matches('\r').to_owned());
            if self.aqui().is_some() {
                self.andar(1);
            }
        }
        let cheias = linhas.iter().rposition(|l| !l.is_empty()).map_or(0, |n| n + 1);
        let sobras = linhas.len() - cheias;
        let mut s = String::new();
        if dobrado {
            let recuada = |l: &str| l.starts_with([' ', '\t']);
            let mut antes: Option<&str> = None;
            let mut vazias = 0;
            for l in &linhas[..cheias] {
                if l.is_empty() {
                    vazias += 1;
                    continue;
                }
                match antes {
                    None => s.push_str(&"\n".repeat(vazias)),
                    Some(a) if recuada(a) || recuada(l) => s.push_str(&"\n".repeat(vazias + 1)),
                    Some(_) if vazias == 0 => s.push(' '),
                    Some(_) => s.push_str(&"\n".repeat(vazias)),
                }
                s.push_str(l);
                antes = Some(l);
                vazias = 0;
            }
        } else {
            s = linhas[..cheias].join("\n");
        }
        match fim {
            '-' => {}
            '+' => s.push_str(&"\n".repeat(sobras + usize::from(cheias > 0))),
            _ if cheias > 0 => s.push('\n'),
            _ => {}
        }
        Ok(s)
    }
}

fn branco(c: Option<char>) -> bool {
    c.is_none_or(|c| VAZIOS.contains(&c))
}

/// Só estes separam. Um espaço rígido é letra como outra qualquer.
const VAZIOS: [char; 4] = [' ', '\t', '\r', '\n'];

/// `!!int "1"` é um número, mesmo escrito entre aspas.
fn com_tipo(tipo: &str, v: Value) -> Value {
    match v {
        Value::String(t) if ["!int", "!float", "!bool", "!null"].contains(&tipo) => tipado(t),
        v => v,
    }
}

/// Sem aspas, `true`, `null` e números simples têm tipo. O resto fica como foi escrito: `010`,
/// `yes` e datas não viram outra coisa.
fn tipado(t: String) -> Value {
    match t.as_str() {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        "true" | "True" | "TRUE" => return Value::Bool(true),
        "false" | "False" | "FALSE" => return Value::Bool(false),
        _ => {}
    }
    let numerico = t.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '.')) && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'));
    if numerico {
        if let Ok(n) = t.parse::<i64>()
            && n.to_string() == t
        {
            return n.into();
        }
        if (t.contains('.') || t.contains(['e', 'E']))
            && let Ok(n) = t.parse::<f64>()
            && let Some(n) = Number::from_f64(n)
            && numero(&n) == t
        {
            return Value::Number(n);
        }
    }
    Value::String(t)
}

/// O texto de um valor simples, como a pessoa escreveria.
pub fn texto_de(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => numero(n),
        v => v.to_string(),
    }
}

/// Um sim ou não escrito de qualquer jeito.
pub fn verdade(v: &Value, padrao: bool) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "yes" | "on" | "true" | "sim" => true,
            "no" | "off" | "false" | "nao" | "não" => false,
            _ => padrao,
        },
        Value::Number(n) => n.as_f64() != Some(0.),
        _ => padrao,
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;

    fn ida_e_volta(v: Value) {
        let Value::Object(m) = &v else { panic!() };
        let t = escrever(m);
        assert_eq!(ler(&t).unwrap_or_else(|e| panic!("{e}\n{t}")), v, "\n{t}");
    }

    #[test]
    fn escreve_como_antes() {
        let v = json!({"schemaVersion": 1, "name": "CEP v2", "url": "{{base}}/cep/{{cep}}", "vazio": "", "n": "123", "sim": "yes",
            "params": [{"key": "a", "value": "b", "enabled": true}, {"key": "x"}], "body": {"mode": "json", "raw": "{\n  \"a\": 1\n}"}, "nada": [], "mapa": {}, "nulo": null});
        let t = escrever(v.as_object().unwrap());
        assert_eq!(
            t,
            "schemaVersion: 1\nname: CEP v2\nurl: '{{base}}/cep/{{cep}}'\nvazio: ''\nn: '123'\nsim: 'yes'\nparams:\n- key: a\n  value: b\n  enabled: true\n- key: x\nbody:\n  mode: json\n  raw: |-\n    {\n      \"a\": 1\n    }\nnada: []\nmapa: {}\nnulo: null\n"
        );
        ida_e_volta(v);
    }

    #[test]
    fn volta_igual() {
        ida_e_volta(json!({"a": [[1, 2], [{"b": [3]}], []], "b": "linha\n\n  recuada\n", "c": " comeca\ncom espaço", "d": "tab\tdentro", "e": "fim \n", "f": "é: isso # não", "g": "'", "h": "\"", "i": "- x", "j": "\n", "k": "a\r\nb"}));
        let longo = "palavra comprida ".repeat(20);
        ida_e_volta(json!({"longo": longo.trim_end(), "aspas": format!("{{{{x}}}} {}", longo.trim_end()), "duplo": format!("\u{1}{longo}"), "x": 1.5, "y": 1e20, "z": -3}));
    }

    #[test]
    fn escrito_na_mao() {
        let t = "# comentário\n---\nname: Olá mundo   # fim\nporta: 8080\nligado: yes\nlista: [a, 'b c', {x: 1, \"y\":2}]\nmapa: {a: 1,\n  b: [2, 3]}\ntexto: >\n  uma linha\n  que segue\n\n  outra\ncontinua: isto\n  segue aqui\nbase: &b\n  um: 1\nfilho:\n  <<: *b\n  dois: 2\nitens:\n  - a\n  -\n    b: 1\n    c: 2\n  - - 1\n    - 2\nurl: http://x.com:80/a?b=c#d\nvazio:\nfim: |\n    com recuo\n      maior\n";
        let v = ler(t).unwrap();
        assert_eq!(v["name"], "Olá mundo");
        assert_eq!(v["porta"], 8080);
        assert!(verdade(&v["ligado"], false));
        assert_eq!(v["lista"], json!(["a", "b c", {"x": 1, "y": 2}]));
        assert_eq!(v["mapa"], json!({"a": 1, "b": [2, 3]}));
        assert_eq!(v["texto"], "uma linha que segue\noutra\n");
        assert_eq!(v["continua"], "isto segue aqui");
        assert_eq!(v["filho"], json!({"dois": 2, "um": 1}));
        assert_eq!(v["itens"], json!(["a", {"b": 1, "c": 2}, [1, 2]]));
        assert_eq!(v["url"], "http://x.com:80/a?b=c#d");
        assert_eq!(v["vazio"], Value::Null);
        assert_eq!(v["fim"], "com recuo\n  maior\n");
    }

    #[test]
    fn estragado_diz_a_linha() {
        for (t, linha) in [("a: 1\n<<<<<<< HEAD\nb: 2\n", 2), ("a: 'sem fim\nb: 1\n", 3), ("a:\n  b: 1\n c: 2\n", 3), ("a: [1, 2\n", 2), ("a: b: c\n", 1), ("a:\n\tb: 1\n", 2)] {
            let e = ler(t).expect_err(t);
            assert_eq!(e.linha, linha, "{t:?} {e}");
        }
    }
}
