//! Um arquivo YAML por item, do mesmo jeito que o Conduit 1 grava.
//!
//! O que ninguém mexeu no app não é regravado, nem que esteja escrito de outro jeito. O que mudou
//! por fora só é trocado quando a mesma coisa mudou aqui, e aí a versão do disco vai antes para
//! `.conduit/conflitos`.
use super::{
    cofre::{Cofre, Segredos, criar_so_minha, da_variavel},
    modelo::{Ambiente, Arvore, Certificado, Conteudo, Grupo, Linha, No, Ordem, ler_linhas, sem_segredo},
    variaveis::GLOBAIS,
    yaml::{self, Mapa, texto_de, verdade},
};
use anyhow::{Context, Result};
use base::dados;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::SystemTime,
};

/// Quando o arquivo foi tocado e quanto ele tem. Muda se alguém escreveu nele.
type Marca = (Option<SystemTime>, u64);

struct Lido {
    /// Como eu escreveria o que li. Vazio quando o arquivo precisa ser regravado de todo jeito.
    texto: String,
    marca: Marca,
}

/// O que se sabe do disco de um workspace.
pub struct Disco {
    pub raiz: PathBuf,
    pub cofre: Cofre,
    arquivos: BTreeMap<String, Lido>,
    segredos: Segredos,
    estado: String,
}

/// O que veio na leitura além da árvore.
#[derive(Debug, Default)]
pub struct Avisos {
    /// Arquivos que não consegui ler, com o motivo. Ficam no lugar, sem ninguém tocar.
    pub ilegiveis: Vec<(String, String)>,
    pub cofre: Option<String>,
    /// Segredos que estavam em texto puro num arquivo.
    pub soltos: usize,
}

#[derive(Debug, Default)]
pub struct Resumo {
    pub escritos: usize,
    pub apagados: usize,
    /// Arquivos que mudaram aqui e fora. A versão de fora foi guardada em `.conduit/conflitos`.
    pub conflitos: Vec<String>,
    pub cofre: Option<String>,
    /// Há coisa nova no disco que ainda não está na memória.
    pub reler: bool,
}

/// O nome de arquivo de um item: sem acento, minúsculo, com hífen no lugar do resto.
pub fn slug(nome: &str) -> String {
    static LETRAS: LazyLock<HashMap<char, &str>> = LazyLock::new(|| include_str!("ascii.txt").lines().filter_map(|l| l.chars().next().map(|c| (c, &l[c.len_utf8()..]))).collect());
    let mut s = String::new();
    let mut por = |c: char| {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    };
    for c in nome.chars() {
        match c {
            c if c.is_ascii() => por(c),
            // Letras de largura cheia, comuns em texto japonês.
            '\u{ff01}'..='\u{ff5e}' => por(char::from_u32(c as u32 - 0xfee0).unwrap_or('-')),
            '\u{3000}' => por(' '),
            c => LETRAS.get(&c).into_iter().flat_map(|t| t.chars()).for_each(&mut por),
        }
    }
    s.truncate(s.trim_end_matches('-').len());
    s
}

fn slug_livre(nome: &str, usados: &mut HashSet<String>) -> String {
    let mut base = slug(nome);
    base.truncate(60);
    if base.is_empty() {
        base = "item".into();
    }
    let livre = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(|t| !usados.contains(t)).unwrap();
    usados.insert(livre.clone());
    livre
}

fn marca(p: &Path) -> Option<Marca> {
    fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| (m.modified().ok(), m.len()))
}

/// Lê um YAML que precisa ser um mapa. Arquivo vazio é um mapa vazio.
fn ler_mapa(p: &Path) -> Result<Mapa, String> {
    let bytes = fs::read(p).map_err(|e| e.to_string())?;
    let texto = String::from_utf8(bytes).map_err(|_| "não está em UTF-8".to_owned())?;
    // Quebra do Windows, que o Conduit 1 escreve por lá.
    let texto = texto.strip_prefix('\u{feff}').unwrap_or(&texto).replace("\r\n", "\n");
    if texto.trim().is_empty() {
        return Ok(Mapa::new());
    }
    match yaml::ler(&texto) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err("não é um mapa de campos".into()),
        Err(e) => Err(format!("linha {}: {}", e.linha, e.motivo)),
    }
}

/// Todos os YAML do workspace, com o caminho relativo em barras normais.
fn varrer(raiz: &Path) -> BTreeMap<String, Marca> {
    fn ir(raiz: &Path, p: &Path, v: &mut BTreeMap<String, Marca>) {
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            let c = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                ir(raiz, &c, v);
            } else if c.extension().is_some_and(|x| x == "yaml")
                && let Some(m) = marca(&c)
            {
                v.insert(relativo(raiz, &c), m);
            }
        }
    }
    let mut v = BTreeMap::new();
    for nome in ["settings.yaml", "globals.yaml"] {
        if let Some(m) = marca(&raiz.join(nome)) {
            v.insert(nome.into(), m);
        }
    }
    for pasta in ["environments", "collections"] {
        ir(raiz, &raiz.join(pasta), &mut v);
    }
    v
}

fn relativo(raiz: &Path, p: &Path) -> String {
    p.strip_prefix(raiz).unwrap_or(p).components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Um arquivo pronto para gravar.
struct Pronto {
    caminho: String,
    texto: String,
    segredo: bool,
}

struct Leitura<'a> {
    raiz: &'a Path,
    cofre: Segredos,
    avisos: Avisos,
    arquivos: BTreeMap<String, Lido>,
}

impl Leitura<'_> {
    fn mapa(&mut self, p: &Path) -> Option<Mapa> {
        match ler_mapa(p) {
            Ok(m) => Some(m),
            Err(e) => {
                self.avisos.ilegiveis.push((relativo(self.raiz, p), e));
                None
            }
        }
    }

    /// Traz do cofre o valor das secretas e conta as que estavam em claro no arquivo.
    fn preencher(&mut self, v: &mut [Linha], dono: &str) -> usize {
        let mut soltos = 0;
        for l in v.iter_mut().filter(|l| l.secreta) {
            if l.valor.is_empty() {
                l.valor = self.cofre.get(&da_variavel(dono, &l.chave)).cloned().unwrap_or_default();
            } else {
                soltos += 1;
            }
        }
        self.avisos.soltos += soltos;
        soltos
    }

    fn anotar(&mut self, p: &Path, m: &Mapa, soltos: usize) {
        if let Some(marca) = marca(p) {
            let texto = if soltos == 0 { yaml::escrever(m) } else { String::new() };
            self.arquivos.insert(relativo(self.raiz, p), Lido { texto, marca });
        }
    }

    fn grupo(&mut self, pasta: &Path, arquivo: &str) -> Option<(No, i64)> {
        let mut dentro: Vec<_> = fs::read_dir(pasta).ok()?.flatten().map(|e| e.path()).collect();
        if dentro.is_empty() {
            return None;
        }
        dentro.sort();
        let p = pasta.join(arquivo);
        let nome = pasta.file_name()?.to_string_lossy().into_owned();
        let existe = p.is_file();
        let m = if existe { self.mapa(&p) } else { None };
        let legivel = m.is_some();
        let (mut no, seq) = No::de_mapa(m.unwrap_or_default(), &nome, false);
        let id = no.id.clone();
        let mut filhos = Vec::new();
        for c in dentro {
            if c.is_dir() {
                filhos.extend(self.grupo(&c, "_folder.yaml"));
            } else if c.extension().is_some_and(|x| x == "yaml") && !c.file_name().is_some_and(|n| n.to_string_lossy().starts_with('_')) {
                let Some(m) = self.mapa(&c).filter(|m| !m.is_empty()) else { continue };
                let (r, seq) = No::de_mapa(m, &c.file_stem().unwrap_or_default().to_string_lossy(), true);
                self.anotar(&c, &r.para_mapa(seq.max(0) as usize, &mut |_, _| {}), 0);
                filhos.push((r, seq));
            }
        }
        filhos.sort_by_key(|(_, s)| *s);
        if let Some(g) = no.grupo_mut() {
            g.itens = filhos.into_iter().map(|(n, _)| n).collect();
            let soltos = self.preencher(&mut g.variaveis, &id);
            if legivel {
                self.anotar(&p, &no.para_mapa(seq.max(0) as usize, &mut |_, _| {}), soltos);
            }
        }
        Some((no, seq))
    }
}

impl Disco {
    pub fn novo(raiz: &Path, conta: &Path) -> Self {
        Self { raiz: raiz.into(), cofre: Cofre::novo(raiz, conta), arquivos: BTreeMap::new(), segredos: Segredos::new(), estado: String::new() }
    }

    pub fn ler(&mut self) -> (Arvore, Avisos) {
        let raiz = self.raiz.clone();
        let mut avisos = Avisos::default();
        let segredos = self.cofre.ler().unwrap_or_else(|e| {
            avisos.cofre = Some(e.to_string());
            Segredos::new()
        });
        let mut l = Leitura { raiz: &raiz, cofre: segredos.clone(), avisos, arquivos: BTreeMap::new() };
        let mut a = Arvore::default();

        let p = raiz.join("settings.yaml");
        if p.is_file()
            && let Some(m) = l.mapa(&p)
        {
            por_ajustes(&mut a, m);
            l.anotar(&p, &ajustes(&a), 0);
        }
        let p = raiz.join("globals.yaml");
        if p.is_file()
            && let Some(m) = l.mapa(&p)
        {
            a.globais = ler_linhas(m.get("values"));
            let soltos = l.preencher(&mut a.globais, GLOBAIS);
            l.anotar(&p, &globais(&a, &mut |_, _| {}), soltos);
        }

        let mut envs = Vec::new();
        let mut arquivos: Vec<_> = fs::read_dir(raiz.join("environments")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "yaml")).collect();
        arquivos.sort();
        for p in arquivos {
            let Some(m) = l.mapa(&p).filter(|m| !m.is_empty()) else { continue };
            let reserva = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let (mut e, seq) = ler_ambiente(m, &reserva);
            let id = e.id.clone();
            let soltos = l.preencher(&mut e.valores, &id);
            l.anotar(&p, &ambiente(&e, seq.max(0) as usize, &mut |_, _| {}), soltos);
            envs.push((e, seq));
        }
        envs.sort_by_key(|(_, s)| *s);
        a.ambientes = envs.into_iter().map(|(e, _)| e).collect();

        let mut cols = Vec::new();
        let mut pastas: Vec<_> = fs::read_dir(raiz.join("collections")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        pastas.sort();
        for p in pastas {
            cols.extend(l.grupo(&p, "_collection.yaml"));
        }
        cols.sort_by_key(|(_, s)| *s);
        a.collections = cols.into_iter().map(|(c, _)| c).collect();

        self.estado = fs::read_to_string(raiz.join(ESTADO)).unwrap_or_default();
        if let Ok(Value::Object(m)) = serde_json::from_str(&self.estado) {
            if let Some(v) = m.get("activeEnv") {
                a.ativo = Some(texto_de(v)).filter(|t| !t.is_empty());
            }
            if let Some(v) = m.get("sortMode") {
                a.ordem = ordem_de(&texto_de(v));
            }
            if let Some(v) = m.get("expandidos").and_then(Value::as_array) {
                let abertos: HashSet<String> = v.iter().map(texto_de).collect();
                grupos_mut(&mut a.collections, &mut |id, g| g.aberto = abertos.contains(id));
            }
        }
        self.arquivos = l.arquivos;
        self.segredos = segredos;
        (a, l.avisos)
    }

    /// Onde está gravado o item com este id.
    pub fn arquivo_de(&self, id: &str) -> Option<PathBuf> {
        let linhas = [format!("id: {id}"), format!("id: '{id}'"), format!("id: \"{id}\"")];
        self.arquivos.iter().find(|(_, l)| l.texto.lines().any(|l| linhas.iter().any(|x| x == l))).map(|(c, _)| self.raiz.join(c))
    }

    /// Se alguém escreveu no workspace desde a última vez que olhei.
    pub fn mudou_por_fora(&self) -> bool {
        let agora = varrer(&self.raiz);
        self.arquivos.iter().any(|(c, l)| agora.get(c) != Some(&l.marca)) || agora.keys().any(|c| !self.arquivos.contains_key(c))
    }

    pub fn gravar(&mut self, a: &Arvore) -> Result<Resumo> {
        let mut r = Resumo::default();
        for sub in ["environments", "collections"] {
            criar_so_minha(&self.raiz.join(sub))?;
        }
        self.gravar_estado(a);

        let mut segredos = Segredos::new();
        let prontos = preparar(a, &mut segredos);

        // Só vai ao cofre o que mudou aqui, para não desfazer o que outra janela guardou. E ele vai
        // antes dos arquivos: se falhar, quem ainda tem segredo em claro fica como está.
        let mudaram: Vec<(&String, &String)> = segredos.iter().filter(|(k, v)| self.segredos.get(*k).map_or("", String::as_str) != v.as_str()).collect();
        if !mudaram.is_empty()
            && let Err(e) = self.cofre.mudar(|c| c.extend(mudaram.iter().map(|(k, v)| ((*k).clone(), (*v).clone()))))
        {
            r.cofre = Some(format!("{e:#}"));
        }
        let cofre_ok = r.cofre.is_none();
        if cofre_ok {
            self.segredos.extend(segredos);
        }

        let agora = varrer(&self.raiz);
        let muitos = prontos.iter().filter(|p| self.arquivos.get(&p.caminho).is_none_or(|l| l.texto != p.texto)).count() > 8;
        let mut vivos = BTreeSet::new();
        for p in prontos {
            vivos.insert(p.caminho.clone());
            let caminho = self.raiz.join(&p.caminho);
            let no_disco = agora.get(&p.caminho);
            let lido = self.arquivos.get(&p.caminho);
            if let Some(l) = lido.filter(|l| l.texto == p.texto) {
                r.reler |= no_disco != Some(&l.marca);
                continue;
            }
            if p.segredo && !cofre_ok && no_disco.is_some() {
                continue;
            }
            if no_disco.is_some() && no_disco != lido.map(|l| &l.marca) && fs::read(&caminho).ok().is_none_or(|b| b != p.texto.as_bytes()) {
                guardar_conflito(&self.raiz, &p.caminho)?;
                r.conflitos.push(p.caminho.clone());
            }
            if muitos { dados::gravar_ligeiro(&caminho, p.texto.as_bytes())? } else { dados::gravar_bytes(&caminho, p.texto.as_bytes())? }
            r.escritos += 1;
            let marca = marca(&caminho).context("o arquivo sumiu logo depois de gravado")?;
            self.arquivos.insert(p.caminho, Lido { texto: p.texto, marca });
        }

        // Sai do disco só o que eu li e que deixou de existir na árvore. Arquivo que apareceu por
        // fora, ou que não consegui ler, nunca é apagado.
        let sobraram: Vec<String> = self.arquivos.keys().filter(|c| !vivos.contains(*c)).cloned().collect();
        for c in sobraram {
            let lido = self.arquivos.remove(&c);
            let Some(m) = agora.get(&c) else { continue };
            if lido.is_some_and(|l| l.marca != *m) {
                guardar_conflito(&self.raiz, &c)?;
                r.conflitos.push(c.clone());
            }
            let p = self.raiz.join(&c);
            fs::remove_file(&p).with_context(|| format!("Não consegui apagar {c}"))?;
            r.apagados += 1;
            let mut pasta = p.parent();
            while let Some(d) = pasta.filter(|d| d.starts_with(self.raiz.join("collections")) && *d != self.raiz.join("collections")) {
                if fs::remove_dir(d).is_err() {
                    break;
                }
                pasta = d.parent();
            }
        }
        r.reler |= agora.keys().any(|c| !self.arquivos.contains_key(c) && !vivos.contains(c) && ler_mapa(&self.raiz.join(c)).is_ok_and(|m| !m.is_empty()));
        Ok(r)
    }

    /// Ambiente ativo, ordem e pastas abertas são de quem usa, e não do projeto.
    fn gravar_estado(&mut self, a: &Arvore) {
        let mut abertos = Vec::new();
        a.andar(&mut |n, _| {
            if n.como_grupo().is_some_and(|g| g.aberto) {
                abertos.push(n.id.clone());
            }
        });
        abertos.sort();
        let texto = serde_json::to_string_pretty(&json!({"activeEnv": a.ativo, "sortMode": a.ordem.chave(), "expandidos": abertos})).unwrap_or_default();
        // É conforto: se não gravar, o app abre como antes.
        if texto != self.estado && dados::gravar_ligeiro(&self.raiz.join(ESTADO), texto.as_bytes()).is_ok() {
            self.estado = texto;
        }
    }
}

const ESTADO: &str = ".conduit/estado.json";

fn ordem_de(t: &str) -> Ordem {
    Ordem::TODAS.into_iter().find(|o| o.chave() == t).unwrap_or_default()
}

fn grupos_mut(v: &mut [No], f: &mut dyn FnMut(&str, &mut Grupo)) {
    for n in v {
        let id = n.id.clone();
        if let Some(g) = n.grupo_mut() {
            f(&id, g);
            grupos_mut(&mut g.itens, f);
        }
    }
}

/// Copia a versão do disco, com o caminho inteiro, antes de escrever por cima.
fn guardar_conflito(raiz: &Path, caminho: &str) -> Result<()> {
    let alvo = raiz.join(".conduit/conflitos").join(chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string()).join(caminho);
    fs::create_dir_all(alvo.parent().context("sem pasta")?)?;
    fs::copy(raiz.join(caminho), &alvo).with_context(|| format!("Não consegui guardar a versão do disco de {caminho}"))?;
    Ok(())
}

fn por_ajustes(a: &mut Arvore, mut m: Mapa) {
    a.ativo = m.shift_remove("activeEnv").map(|v| texto_de(&v)).filter(|t| !t.is_empty());
    a.ordem = ordem_de(&m.shift_remove("sortMode").map(|v| texto_de(&v)).unwrap_or_default());
    a.ca = m.shift_remove("caFile").map(|v| texto_de(&v)).unwrap_or_default();
    let mapas = |v: Option<Value>| match v {
        Some(Value::Array(v)) => v.into_iter().filter_map(|v| if let Value::Object(m) = v { Some(m) } else { None }).collect(),
        _ => Vec::new(),
    };
    a.certificados = mapas(m.shift_remove("certificates"))
        .into_iter()
        .map(|c: Mapa| {
            let t = |k: &str| c.get(k).map(texto_de).unwrap_or_default();
            Certificado { host: t("host"), arquivo: t("file"), ligado: c.get("enabled").is_none_or(|v| verdade(v, true)), cru: c }
        })
        .collect();
    a.servidores = mapas(m.shift_remove("sftp"));
    m.shift_remove("schemaVersion");
    a.resto = m;
}

fn ajustes(a: &Arvore) -> Mapa {
    let certificados: Vec<Value> = a
        .certificados
        .iter()
        .map(|c| {
            let mut m = c.cru.clone();
            m.insert("host".into(), c.host.clone().into());
            m.insert("file".into(), c.arquivo.clone().into());
            m.insert("enabled".into(), c.ligado.into());
            Value::Object(m)
        })
        .collect();
    let mut m = Mapa::new();
    m.insert("schemaVersion".into(), 1.into());
    m.insert("certificates".into(), certificados.into());
    m.insert("caFile".into(), a.ca.clone().into());
    m.insert("sftp".into(), a.servidores.iter().cloned().map(Value::Object).collect());
    m.extend(a.resto.clone());
    m
}

type Recolher<'a> = &'a mut dyn FnMut(&str, &Linha);

fn globais(a: &Arvore, s: Recolher) -> Mapa {
    Mapa::from_iter([("schemaVersion".to_owned(), 1.into()), ("values".to_owned(), sem_segredo(&a.globais, GLOBAIS, s))])
}

fn ambiente(e: &Ambiente, seq: usize, s: Recolher) -> Mapa {
    let mut m = Mapa::new();
    m.insert("schemaVersion".into(), 1.into());
    m.insert("id".into(), e.id.clone().into());
    m.insert("seq".into(), seq.into());
    m.insert("name".into(), e.nome.clone().into());
    let v = sem_segredo(&e.valores, &e.id, s);
    if v.as_array().is_some_and(|v| !v.is_empty()) {
        m.insert("values".into(), v);
    }
    m.extend(e.resto.clone());
    m
}

fn ler_ambiente(mut m: Mapa, reserva: &str) -> (Ambiente, i64) {
    let mut t = |k: &str| m.shift_remove(k).map(|v| texto_de(&v)).unwrap_or_default();
    let ou = |t: String| if t.is_empty() { reserva.to_owned() } else { t };
    let (id, nome, seq) = (ou(t("id")), ou(t("name")), t("seq").trim().parse().unwrap_or(999));
    let valores = ler_linhas(m.get("values"));
    m.shift_remove("values");
    m.shift_remove("schemaVersion");
    m.retain(|_, v| !v.is_null());
    (Ambiente { id, nome, valores, resto: m }, seq)
}

/// Todos os arquivos que esta árvore pede, na ordem em que vão para o disco.
fn preparar(a: &Arvore, segredos: &mut Segredos) -> Vec<Pronto> {
    let mut v = Vec::new();
    let mut por = |caminho: String, faz: &mut dyn FnMut(Recolher) -> Mapa| {
        let mut segredo = false;
        let m = faz(&mut |dono, l| {
            segredo = true;
            segredos.insert(da_variavel(dono, &l.chave), l.valor.clone());
        });
        v.push(Pronto { caminho, texto: yaml::escrever(&m), segredo });
    };
    por("settings.yaml".into(), &mut |_| ajustes(a));
    let mut usados = HashSet::new();
    for (i, e) in a.ambientes.iter().enumerate() {
        let nome = slug_livre(if e.nome.is_empty() { &e.id } else { &e.nome }, &mut usados);
        por(format!("environments/{nome}.yaml"), &mut |s| ambiente(e, i, s));
    }
    por("globals.yaml".into(), &mut |s| globais(a, s));
    fn grupo(pasta: String, arquivo: &str, n: &No, seq: usize, por: &mut dyn FnMut(String, &mut dyn FnMut(Recolher) -> Mapa)) {
        por(format!("{pasta}/{arquivo}"), &mut |s| n.para_mapa(seq, s));
        let mut usados = HashSet::new();
        for (i, f) in n.itens().iter().enumerate() {
            let nome = slug_livre(&f.nome, &mut usados);
            if f.e_request() { por(format!("{pasta}/{nome}.yaml"), &mut |s| f.para_mapa(i, s)) } else { grupo(format!("{pasta}/{nome}"), "_folder.yaml", f, i, por) }
        }
    }
    let mut usados = HashSet::new();
    for (i, c) in a.collections.iter().enumerate() {
        let nome = slug_livre(if c.nome.is_empty() { "collection" } else { &c.nome }, &mut usados);
        grupo(format!("collections/{nome}"), "_collection.yaml", c, i, &mut por);
    }
    v
}

/// A árvore num JSON só, como as versões mais antigas guardavam em `tree.json`.
pub fn de_json(v: &Value) -> Arvore {
    fn no(v: &Value) -> Option<No> {
        let m = v.as_object()?.clone();
        let filhos: Vec<No> = m.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(no).collect();
        let request = m.get("type").is_some_and(|t| t == "request");
        let (mut n, _) = No::de_mapa(m, "item", request);
        if let Conteudo::Grupo(g) = &mut n.conteudo {
            g.itens = filhos;
        }
        Some(n)
    }
    let mut a = Arvore::default();
    let mut m = v.as_object().cloned().unwrap_or_default();
    let tirar = |m: &mut Mapa, k: &str| m.shift_remove(k).and_then(|v| if let Value::Array(v) = v { Some(v) } else { None }).unwrap_or_default();
    a.collections = tirar(&mut m, "collections").iter().filter_map(no).collect();
    a.ambientes = tirar(&mut m, "environments").into_iter().filter_map(|e| Some(ler_ambiente(e.as_object()?.clone(), "ambiente").0)).collect();
    a.globais = ler_linhas(m.shift_remove("globals").as_ref());
    por_ajustes(&mut a, m);
    a
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::nucleo::modelo::Request;

    fn pasta(nome: &str) -> PathBuf {
        let base = std::env::temp_dir();
        let p = base.join(format!("conduit-{nome}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn exemplo() -> Arvore {
        Arvore {
            collections: vec![No::collection("Brasil API", vec![No::pasta("Localidade", vec![No::request("CEP v2", Request::novo("GET", "{{base}}/cep")), No::request("CEP v2", Request::novo("GET", "x"))])])],
            ambientes: vec![Ambiente::novo("Público", vec![Linha::nova("base", "http://a"), Linha::segredo("token", "xyz")])],
            globais: vec![Linha::segredo("g", "senha-global")],
            ..Default::default()
        }
    }

    #[test]
    fn nome_de_arquivo() {
        assert_eq!(slug("  Olá, Mundo! ção nº 1 "), "ola-mundo-cao-no-1");
        assert_eq!(slug("a–b ½ ＡＢ"), "ab-12-ab");
        assert_eq!(slug("日本"), "");
        let mut u = HashSet::new();
        assert_eq!([slug_livre("a", &mut u), slug_livre("Á", &mut u), slug_livre("日", &mut u)], ["a", "a-2", "item"]);
    }

    #[test]
    fn vai_e_volta_sem_mexer_no_que_nao_mudou() {
        let p = pasta("volta");
        let (ws, conta) = (p.join("ws"), p.join("conta"));
        let a = exemplo();
        let mut d = Disco::novo(&ws, &conta);
        let r = d.gravar(&a).unwrap();
        assert_eq!((r.escritos, r.apagados, r.reler), (7, 0, false), "{r:?}");
        assert!(ws.join("collections/brasil-api/localidade/cep-v2-2.yaml").is_file());
        assert!(!fs::read_to_string(ws.join("environments/publico.yaml")).unwrap().contains("xyz"));
        let mut d = Disco::novo(&ws, &conta);
        let (b, avisos) = d.ler();
        assert!(avisos.ilegiveis.is_empty() && avisos.soltos == 0 && avisos.cofre.is_none(), "{avisos:?}");
        assert_eq!(b.ambientes[0].valores[1].valor, "xyz");
        assert_eq!(b.globais[0].valor, "senha-global");
        assert_eq!(b.caminho(&a.collections[0].itens()[0].itens()[1].id), "Brasil API / Localidade / CEP v2");
        assert_eq!(d.gravar(&b).unwrap().escritos, 0);
        assert!(!d.mudou_por_fora());

        // Escrito à mão, com comentário: fica como está enquanto ninguém mexer nele aqui.
        let cep = ws.join("collections/brasil-api/localidade/cep-v2.yaml");
        let mao = format!("# meu comentário\n{}", fs::read_to_string(&cep).unwrap());
        fs::write(&cep, &mao).unwrap();
        assert!(d.mudou_por_fora());
        assert!(d.gravar(&b).unwrap().reler);
        assert_eq!(fs::read_to_string(&cep).unwrap(), mao);

        // Mudou dos dois lados: vale o daqui, e o de fora vai para conflitos.
        let mut c = b.clone();
        let id = c.collections[0].itens()[0].itens()[0].id.clone();
        c.no_mut(&id).unwrap().request_mut().unwrap().url = "novo".into();
        let r = d.gravar(&c).unwrap();
        assert_eq!((r.escritos, r.conflitos.len()), (1, 1));
        assert!(fs::read_to_string(&cep).unwrap().contains("url: novo"));

        // Arquivo novo e arquivo quebrado de fora não são apagados.
        fs::write(ws.join("environments/novo.yaml"), "name: Novo\nvalues: []\n").unwrap();
        fs::write(ws.join("environments/ruim.yaml"), "<<<<<<< HEAD\nname: x\n").unwrap();
        let r = d.gravar(&c).unwrap();
        assert!(r.reler && r.apagados == 0 && ws.join("environments/novo.yaml").is_file());
        let (mut e, avisos) = d.ler();
        assert_eq!(avisos.ilegiveis.len(), 1);
        assert_eq!(e.ambientes.len(), 2);

        // Tirar da árvore tira do disco, com a pasta que ficou vazia.
        e.collections[0].grupo_mut().unwrap().itens.clear();
        let r = d.gravar(&e).unwrap();
        assert_eq!(r.apagados, 3, "{r:?}");
        assert!(!ws.join("collections/brasil-api/localidade").exists() && ws.join("collections/brasil-api").is_dir());
        fs::remove_dir_all(&p).unwrap();
    }

    #[test]
    fn segredo_solto_vai_para_o_cofre() {
        let p = pasta("solto");
        let ws = p.join("ws");
        fs::create_dir_all(ws.join("environments")).unwrap();
        fs::write(ws.join("environments/a.yaml"), "name: a\nvalues:\n- key: t\n  value: claro\n  secret: true\n").unwrap();
        let mut d = Disco::novo(&ws, &p.join("conta"));
        let (a, avisos) = d.ler();
        assert_eq!((avisos.soltos, a.ambientes[0].valores[0].valor.as_str()), (1, "claro"));
        d.gravar(&a).unwrap();
        assert!(!fs::read_to_string(ws.join("environments/a.yaml")).unwrap().contains("claro"));
        assert_eq!(d.ler().0.ambientes[0].valores[0].valor, "claro");
        // Cofre que não aceita: o arquivo com o segredo em claro fica intacto.
        fs::write(ws.join("environments/a.yaml"), "name: a\nvalues:\n- key: t\n  value: outro\n  secret: true\n").unwrap();
        let mut d = Disco::novo(&ws, &p.join("outra-conta"));
        let (a, avisos) = d.ler();
        assert!(avisos.cofre.is_some());
        let r = d.gravar(&a).unwrap();
        assert!(r.cofre.is_some());
        assert!(fs::read_to_string(ws.join("environments/a.yaml")).unwrap().contains("outro"));
        fs::remove_dir_all(&p).unwrap();
    }
}
