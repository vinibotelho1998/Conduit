//! Quais workspaces existem e onde cada um mora. O registro é o mesmo do Conduit 1, e os dois podem
//! usar a mesma pasta.
use super::{
    disco::{Avisos, Disco, de_json, slug},
    modelo::{Arvore, Conteudo, Corpo, No, Request},
    yaml::{Mapa, texto_de},
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// As cores que um workspace pode ter.
pub const CORES: [&str; 6] = ["#8e8e95", "#3ecf8e", "#ff9a3c", "#5aa9e6", "#ff5f70", "#2dd4bf"];
/// Cores que já saíram da lista, e a mais perto de cada uma.
const APOSENTADAS: [(&str, &str); 8] =
    [("#a78bfa", "#8e8e95"), ("#c084fc", "#8e8e95"), ("#f472b6", "#5aa9e6"), ("#4da3ff", "#5aa9e6"), ("#49cc90", "#3ecf8e"), ("#fca130", "#ff9a3c"), ("#f93e3e", "#ff5f70"), ("#50e3c2", "#2dd4bf")];

const GITIGNORE: &str = "# gerado pelo Conduit\n.secrets/\ncerts/\nhistory/\ncookies/\nai-log/\n.conduit/\ntree.json.migrado\n*.tmp\n";
const VERSAO: &str = "2";
const COPIAS: usize = 5;

/// A pasta dos dados. Mudou de nome junto com o programa, e as antigas continuam valendo.
pub fn raiz() -> PathBuf {
    if let Some(p) = std::env::var_os("CONDUIT_HOME").filter(|p| !p.is_empty()) {
        return p.into();
    }
    let casa = base::sistema::casa();
    let nova = casa.join("Conduit");
    for p in [&nova, &casa.join("Dbx-Wire"), &casa.join("DBX-MAN")] {
        if p.is_dir() {
            return p.clone();
        }
    }
    if cfg!(windows) { nova } else { std::env::var_os("XDG_DATA_HOME").filter(|p| !p.is_empty()).map(PathBuf::from).unwrap_or_else(|| casa.join(".local/share")).join("conduit") }
}

/// Onde ficam a chave do cofre e os ajustes deste app.
pub fn conta() -> PathBuf {
    if cfg!(windows) { base::sistema::configuracao().join("conduit") } else { std::env::var_os("XDG_CONFIG_HOME").filter(|p| !p.is_empty()).map(PathBuf::from).unwrap_or_else(|| base::sistema::casa().join(".config")).join("conduit") }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub id: String,
    pub nome: String,
    pub cor: String,
    pub pasta: PathBuf,
}

#[derive(Debug, PartialEq)]
pub enum Criado {
    Novo(Workspace),
    /// Havia uma pasta com este nome fora da lista, e ela voltou com tudo que tinha.
    Voltou(Workspace),
}

pub struct Registro {
    pub raiz: PathBuf,
    cru: Mapa,
}

fn agora() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
}

fn carimbo() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// Um nome de pasta que ainda não existe, com número se o segundo repetir.
fn livre(p: PathBuf) -> PathBuf {
    if !p.exists() {
        return p;
    }
    let nome = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    (2..).map(|n| p.with_file_name(format!("{nome}-{n}"))).find(|p| !p.exists()).unwrap()
}

impl Registro {
    pub fn ler(raiz: &Path) -> Result<Self> {
        super::cofre::criar_so_minha(&raiz.join("workspaces"))?;
        let _ = fs::create_dir_all(raiz.join(".conduit"));
        let mut r = Self { raiz: raiz.into(), cru: Mapa::new() };
        let p = r.arquivo();
        match fs::read(&p) {
            Ok(b) => match serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)) {
                Ok(Value::Object(m)) if m.get("workspaces").is_none_or(Value::is_array) => r.cru = m,
                _ => {
                    // O arquivo quebrado fica guardado, e a lista se refaz pelas pastas.
                    fs::rename(&p, livre(raiz.join(format!("workspaces.json.quebrado-{}", carimbo()))))?;
                    r.refazer();
                    r.gravar()?;
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                r.refazer();
                r.gravar()?;
            }
            Err(e) => return Err(e).context("Não consegui ler a lista de workspaces"),
        }
        let mut mudou = false;
        let base = r.raiz.join("workspaces");
        for w in r.entradas() {
            let cor = w.get("color").map(texto_de).unwrap_or_default().to_lowercase();
            if let Some((_, nova)) = APOSENTADAS.iter().find(|(v, _)| *v == cor) {
                w.insert("color".into(), (*nova).into());
                mudou = true;
            }
            // A pasta de dados mudou de lugar: o caminho gravado aponta para o vazio.
            let esperado = base.join(w.get("id").map(texto_de).unwrap_or_default());
            if !Path::new(&w.get("path").map(texto_de).unwrap_or_default()).is_dir() && esperado.is_dir() {
                w.insert("path".into(), esperado.to_string_lossy().into());
                mudou = true;
            }
        }
        if mudou {
            r.gravar()?;
        }
        Ok(r)
    }

    fn refazer(&mut self) {
        let mut v = Vec::new();
        let mut pastas: Vec<PathBuf> = fs::read_dir(self.raiz.join("workspaces")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| guarda_workspace(p)).collect();
        pastas.sort();
        for (i, p) in pastas.into_iter().enumerate() {
            let id = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            v.push(json!({"id": id, "name": id, "color": CORES[i % CORES.len()], "path": p.to_string_lossy(), "createdAt": agora(), "lastOpenedAt": null}));
        }
        let ativo = v.first().map(|w| w["id"].clone()).unwrap_or_default();
        self.cru = json!({"schemaVersion": 1, "active": ativo, "workspaces": v}).as_object().cloned().unwrap();
    }

    fn arquivo(&self) -> PathBuf {
        self.raiz.join("workspaces.json")
    }

    fn gravar(&self) -> Result<()> {
        base::dados::gravar_bytes(&self.arquivo(), &serde_json::to_vec_pretty(&self.cru)?).context("Não consegui gravar a lista de workspaces")
    }

    fn entradas(&mut self) -> impl Iterator<Item = &mut Mapa> {
        self.cru.entry("workspaces").or_insert_with(|| json!([])).as_array_mut().unwrap().iter_mut().filter_map(Value::as_object_mut)
    }

    pub fn lista(&self) -> Vec<Workspace> {
        self.cru
            .get("workspaces")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .map(|w| {
                let t = |k: &str| w.get(k).map(texto_de).unwrap_or_default();
                let cor = t("color");
                Workspace { id: t("id"), nome: t("name"), cor: if cor.is_empty() { CORES[0].into() } else { cor }, pasta: t("path").into() }
            })
            .filter(|w| !w.id.is_empty())
            .collect()
    }

    pub fn achar(&self, id: &str) -> Option<Workspace> {
        self.lista().into_iter().find(|w| w.id == id)
    }

    /// O que estava aberto, ou o primeiro que tem pasta.
    pub fn ativo(&self) -> Option<Workspace> {
        let id = self.cru.get("active").map(texto_de).unwrap_or_default();
        let l = self.lista();
        l.iter().find(|w| w.id == id && w.pasta.is_dir()).or_else(|| l.iter().find(|w| w.pasta.is_dir())).cloned()
    }

    /// Lê de novo antes de mudar, porque outra janela pode ter mexido.
    fn mudar<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        *self = Self::ler(&self.raiz)?;
        let r = f(self)?;
        self.gravar()?;
        Ok(r)
    }

    fn por<T>(&mut self, id: &str, f: impl FnOnce(&mut Mapa) -> T) -> Result<T> {
        let id = id.to_owned();
        self.mudar(|r| r.entradas().find(|w| w.get("id").is_some_and(|x| texto_de(x) == id)).map(f).context("Este workspace não está mais na lista"))
    }

    /// Cria, ou traz de volta uma pasta que tinha saído da lista.
    pub fn criar(&mut self, nome: &str, cor: Option<&str>) -> Result<Criado> {
        let nome = nome.trim().to_owned();
        if nome.is_empty() {
            bail!("Escolha um nome para o workspace.");
        }
        let id = Some(slug(&nome)).filter(|s| !s.is_empty()).unwrap_or_else(|| "workspace".into());
        let cor = cor.map(str::to_owned);
        self.mudar(|r| {
            let l = r.lista();
            if let Some(w) = l.iter().find(|w| w.nome.trim().to_lowercase() == nome.to_lowercase()) {
                bail!("Já existe um workspace chamado {}.", w.nome);
            }
            // Dois nomes podem dar na mesma pasta, como Projeto e projeto!.
            let id = if l.iter().any(|w| w.id == id) { (2..).map(|n| format!("{id}-{n}")).find(|i| !l.iter().any(|w| w.id == *i)).unwrap() } else { id };
            let pasta = r.raiz.join("workspaces").join(&id);
            let voltou = guarda_workspace(&pasta);
            preparar_pasta(&pasta)?;
            let w = Workspace { id: id.clone(), nome: nome.clone(), cor: cor.unwrap_or_else(|| CORES[l.len() % CORES.len()].into()), pasta: pasta.clone() };
            r.incluir(&w);
            Ok(if voltou { Criado::Voltou(w) } else { Criado::Novo(w) })
        })
    }

    fn incluir(&mut self, w: &Workspace) {
        let m = json!({"id": w.id, "name": w.nome, "color": w.cor, "path": w.pasta.to_string_lossy(), "createdAt": agora(), "lastOpenedAt": null});
        self.cru.entry("workspaces").or_insert_with(|| json!([])).as_array_mut().unwrap().push(m);
        if self.cru.get("active").is_none_or(Value::is_null) {
            self.cru.insert("active".into(), w.id.clone().into());
        }
    }

    /// Põe na lista uma pasta de workspace que está em qualquer lugar, como um repositório clonado.
    pub fn trazer(&mut self, pasta: &Path) -> Result<Workspace> {
        if !guarda_workspace(pasta) {
            bail!("Esta pasta não tem um workspace do Conduit.");
        }
        let pasta = fs::canonicalize(pasta).map(sem_prefixo).unwrap_or_else(|_| pasta.into());
        self.mudar(|r| {
            let l = r.lista();
            if let Some(w) = l.iter().find(|w| fs::canonicalize(&w.pasta).map(sem_prefixo).is_ok_and(|p| p == pasta)) {
                bail!("Esta pasta já está na lista, como {}.", w.nome);
            }
            let nome = pasta.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let base = Some(slug(&nome)).filter(|s| !s.is_empty()).unwrap_or_else(|| "workspace".into());
            let id = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|i| !l.iter().any(|w| w.id == *i) && (!r.raiz.join("workspaces").join(i).exists() || r.raiz.join("workspaces").join(i) == pasta)).unwrap();
            let nome = if l.iter().any(|w| w.nome == nome) { format!("{nome} 2") } else { nome };
            let w = Workspace { id, nome, cor: CORES[l.len() % CORES.len()].into(), pasta: pasta.clone() };
            escrever_gitignore(&pasta)?;
            r.incluir(&w);
            Ok(w)
        })
    }

    pub fn renomear(&mut self, id: &str, nome: &str) -> Result<()> {
        let nome = nome.trim();
        if nome.is_empty() {
            bail!("Escolha um nome para o workspace.");
        }
        self.por(id, |w| w.insert("name".into(), nome.into())).map(|_| ())
    }

    pub fn colorir(&mut self, id: &str, cor: &str) -> Result<()> {
        self.por(id, |w| w.insert("color".into(), cor.into())).map(|_| ())
    }

    pub fn abrir(&mut self, id: &str) -> Result<()> {
        self.por(id, |w| w.insert("lastOpenedAt".into(), agora().into()))?;
        self.cru.insert("active".into(), id.into());
        self.gravar()
    }

    pub fn ordenar(&mut self, ids: &[String]) -> Result<()> {
        self.mudar(|r| {
            if let Some(v) = r.cru.get_mut("workspaces").and_then(Value::as_array_mut) {
                v.sort_by_key(|w| ids.iter().position(|i| w["id"] == **i).unwrap_or(usize::MAX));
            }
            Ok(())
        })
    }

    /// Tira da lista. Com `lixeira`, a pasta vai para `RAIZ/lixeira`, e nada é apagado de vez.
    /// Uma pasta que mora fora da raiz só sai da lista, porque pode ser um repositório de alguém.
    pub fn tirar(&mut self, id: &str, lixeira: bool) -> Result<Option<PathBuf>> {
        self.mudar(|r| {
            let w = r.achar(id).context("Este workspace não está mais na lista")?;
            let mut foi = None;
            // A pasta sai antes. Se falhar, o workspace continua na lista e nada se perde.
            if lixeira && w.pasta.is_dir() && w.pasta.starts_with(r.raiz.join("workspaces")) {
                let p = livre(r.raiz.join("lixeira").join(format!("{id}-{}", carimbo())));
                super::cofre::criar_so_minha(p.parent().unwrap())?;
                mover(&w.pasta, &p).context("Não consegui mover a pasta para a lixeira")?;
                foi = Some(p);
            }
            if let Some(v) = r.cru.get_mut("workspaces").and_then(Value::as_array_mut) {
                v.retain(|w| w["id"] != *id);
            }
            if r.cru.get("active").is_some_and(|a| a == id) {
                let primeiro = r.lista().first().map(|w| w.id.clone());
                r.cru.insert("active".into(), primeiro.into());
            }
            Ok(foi)
        })
    }

    /// Copia tudo menos o cofre e o histórico: segredo não se duplica sem alguém pedir.
    pub fn duplicar(&mut self, id: &str, nome: &str) -> Result<Workspace> {
        let origem = self.achar(id).context("Este workspace não está mais na lista")?;
        let pasta = self.raiz.join("workspaces").join(slug(nome));
        if !self.lista().iter().any(|w| w.id == slug(nome)) && guarda_workspace(&pasta) {
            bail!("Há uma pasta guardada com este nome, de um workspace que saiu da lista. Escolha outro nome.");
        }
        let (Criado::Novo(w) | Criado::Voltou(w)) = self.criar(nome, None)?;
        for sub in ["collections", "environments"] {
            copiar(&origem.pasta.join(sub), &w.pasta.join(sub), &[])?;
        }
        for a in ["settings.yaml", "globals.yaml", ".conduit/estado.json"] {
            let de = origem.pasta.join(a);
            if de.is_file() {
                let para = w.pasta.join(a);
                fs::create_dir_all(para.parent().unwrap())?;
                fs::copy(de, para)?;
            }
        }
        Ok(w)
    }
}

/// O Windows devolve caminhos com `\\?\` na frente, que confundem quem lê.
fn sem_prefixo(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|t| t.strip_prefix(r"\\?\")) {
        Some(t) if !t.starts_with("UNC") => t.into(),
        _ => p,
    }
}

pub fn guarda_workspace(p: &Path) -> bool {
    p.join("settings.yaml").is_file() || p.join("tree.json").is_file() || (p.join("collections").is_dir() && fs::read_dir(p.join("collections")).is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.path().join("_collection.yaml").is_file()))))
}

fn preparar_pasta(p: &Path) -> Result<()> {
    for sub in ["collections", "environments", ".secrets", "certs", "history", "cookies"] {
        super::cofre::criar_so_minha(&p.join(sub))?;
    }
    escrever_gitignore(p)
}

fn escrever_gitignore(p: &Path) -> Result<()> {
    let a = p.join(".gitignore");
    if !a.exists() {
        fs::write(a, GITIGNORE)?;
    }
    Ok(())
}

fn mover(de: &Path, para: &Path) -> std::io::Result<()> {
    match fs::rename(de, para) {
        // Só copia quando a lixeira está em outro disco. Nos outros erros a pasta fica inteira.
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            copiar(de, para, &[])?;
            fs::remove_dir_all(de)
        }
        r => r,
    }
}

fn copiar(de: &Path, para: &Path, menos: &[&str]) -> std::io::Result<()> {
    if !de.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(para)?;
    #[cfg(unix)]
    fs::set_permissions(para, fs::metadata(de)?.permissions())?;
    for e in fs::read_dir(de)?.flatten() {
        let nome = e.file_name();
        if menos.iter().any(|m| nome == *m) {
            continue;
        }
        let tipo = e.file_type()?;
        if tipo.is_dir() {
            copiar(&e.path(), &para.join(nome), &[])?;
        } else if tipo.is_file() {
            fs::copy(e.path(), para.join(nome))?;
        }
    }
    Ok(())
}

/// Lê um workspace. Na primeira vez que esta versão o abre, guarda antes uma cópia inteira em
/// `RAIZ/copias`, sem o histórico.
pub fn abrir(raiz: &Path, w: &Workspace, conta: &Path) -> Result<(Disco, Arvore, Avisos, Option<PathBuf>)> {
    if !w.pasta.is_dir() {
        bail!("A pasta {} não existe mais.", w.pasta.display());
    }
    let marca = w.pasta.join(".conduit/versao");
    let mut copia = None;
    if fs::read_to_string(&marca).ok().is_none_or(|v| v.trim().parse::<u32>().unwrap_or(0) < VERSAO.parse().unwrap()) {
        if guarda_workspace(&w.pasta) {
            copia = Some(guardar_copia(raiz, w)?);
        }
        super::cofre::criar_so_minha(marca.parent().unwrap())?;
        fs::write(&marca, VERSAO)?;
    }
    let mut d = Disco::novo(&w.pasta, conta);
    // O formato de um arquivo só, das primeiras versões, é lido uma vez e vira backup.
    let velho = w.pasta.join("tree.json");
    if !w.pasta.join("settings.yaml").is_file() && velho.is_file() {
        let v: Value = serde_json::from_slice(&fs::read(&velho)?).context("O tree.json deste workspace está quebrado")?;
        let a = de_json(&v);
        d.gravar(&a)?;
        fs::rename(&velho, livre(w.pasta.join("tree.json.migrado")))?;
    }
    let (a, avisos) = d.ler();
    if avisos.soltos > 0 && avisos.cofre.is_none() {
        d.gravar(&a)?;
    }
    Ok((d, a, avisos, copia))
}

/// Copia o workspace e apaga as cópias mais velhas dele.
pub fn guardar_copia(raiz: &Path, w: &Workspace) -> Result<PathBuf> {
    let pasta = raiz.join("copias");
    super::cofre::criar_so_minha(&pasta)?;
    let destino = livre(pasta.join(format!("{}-{}", w.id, carimbo())));
    let parcial = pasta.join(format!(".{}-parcial", w.id));
    let _ = fs::remove_dir_all(&parcial);
    copiar(&w.pasta, &parcial, &["history", ".git"]).context("Não consegui fazer a cópia de segurança")?;
    fs::rename(&parcial, &destino)?;
    let mut dele: Vec<PathBuf> = fs::read_dir(&pasta)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            // O que vem depois do nome tem que ser só a data: `a` não pode apagar as de `a-b`.
            n.strip_prefix(&format!("{}-", w.id)).is_some_and(|r| r.len() >= 15 && r.as_bytes()[8] == b'-' && r.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        })
        .collect();
    dele.sort();
    for p in dele.iter().take(dele.len().saturating_sub(COPIAS)) {
        let _ = fs::remove_dir_all(p);
    }
    Ok(destino)
}

/// O que foi mudado num request e ainda não foi salvo, para voltar na próxima abertura.
pub type Rascunhos = BTreeMap<String, Request>;

fn arquivo_de_rascunhos(pasta: &Path) -> PathBuf {
    pasta.join(".conduit/rascunhos.json")
}

pub fn ler_rascunhos(pasta: &Path) -> Rascunhos {
    let v: BTreeMap<String, Value> = base::dados::ler(&arquivo_de_rascunhos(pasta));
    v.into_iter()
        .filter_map(|(id, v)| {
            let (n, _) = No::de_mapa(v.as_object()?.clone(), &id, true);
            if let Conteudo::Request(r) = n.conteudo { Some((id, *r)) } else { None }
        })
        .collect()
}

pub fn gravar_rascunhos(pasta: &Path, r: &Rascunhos) -> Result<()> {
    let p = arquivo_de_rascunhos(pasta);
    if r.is_empty() {
        return match fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    let mut m = Mapa::new();
    for (id, r) in r {
        let x = No { id: id.clone(), nome: String::new(), conteudo: Conteudo::Request(Box::new(r.clone())), resto: Mapa::new() }.para_mapa(0, &mut |_, _| {});
        // O Conduit 1 só troca o campo que está escrito, então os vazios também vão.
        let mut c = json!({"method": "GET", "url": "", "params": [], "headers": [], "body": {"mode": "none", "raw": ""}, "auth": {"type": "inherit"}, "docs": "", "settings": {}, "rules": []}).as_object().cloned().unwrap();
        for (k, v) in x {
            if c.contains_key(&k) {
                c.insert(k, v);
            }
        }
        m.insert(id.clone(), Value::Object(c));
    }
    super::cofre::criar_so_minha(p.parent().unwrap())?;
    base::dados::gravar_ligeiro(&p, &serde_json::to_vec_pretty(&m)?)
}

/// Uma API pública para a primeira abertura, com um pouco de cada coisa.
pub fn exemplos() -> Arvore {
    use super::modelo::{Ambiente, Auth, Conta, Linha, Modo, Regra, TipoDeAuth};
    let r = |nome: &str, metodo: &str, url: &str, docs: &str, f: &dyn Fn(&mut Request)| {
        let mut r = Request::novo(metodo, url);
        r.docs = docs.into();
        f(&mut r);
        No::request(nome, r)
    };
    let nada = |_: &mut Request| {};
    let com = |mut n: No, v: Vec<Linha>| {
        n.grupo_mut().unwrap().variaveis = v;
        n.grupo_mut().unwrap().aberto = true;
        n
    };
    let regra = |onde: &str, conta: Conta, alvo: &str| Regra { onde: onde.into(), conta, alvo: alvo.into() };
    let comeco = com(
        No::collection(
            "Primeiros passos",
            vec![
                r("Buscar um CEP", "GET", "{{brasilApi}}/cep/v2/{{cep}}", "Aperte **Enviar**. O valor de `{{cep}}` mora na collection e o de `{{brasilApi}}` no ambiente, no canto de cima. Passe o mouse numa variável para ver de onde ela vem.", &nada),
                r("Conferir a resposta", "GET", "{{brasilApi}}/ddd/v1/{{ddd}}", "A aba **Depois** confere a resposta e guarda valores dela. Aqui ela confere o status e guarda o estado na variável `estado`.", &|r| {
                    r.regras = vec![regra("status", Conta::Igual, "200"), regra("cities", Conta::Existe, ""), regra("state", Conta::Guardar, "estado")];
                }),
                r("Usar o que foi guardado", "GET", "{{brasilApi}}/ibge/municipios/v1/{{estado}}", "Usa a variável que o request anterior guardou. Se ela ainda não existe, o Conduit avisa antes de enviar.", &nada),
                r("Mandar um JSON", "POST", "{{eco}}/post", "O httpbin devolve o que recebeu.", &|r| r.corpo = Corpo::novo(Modo::Json, "{\n  \"nome\": \"teste\",\n  \"quando\": \"{{$isoTimestamp}}\"\n}")),
                r("Mandar um formulário", "POST", "{{eco}}/post", "", &|r| r.corpo = Corpo::novo(Modo::Formulario, "campo=valor&outro=com+espa%C3%A7o")),
                r("Entrar com usuário e senha", "GET", "{{eco}}/basic-auth/conduit/segredo", "A senha é uma variável secreta: vai para o cofre, e não para o arquivo.", &|r| r.auth = Auth::nova(TipoDeAuth::Basic, &[("username", "conduit"), ("password", "{{senhaDeExemplo}}")])),
            ],
        ),
        vec![Linha::nova("cep", "01310930"), Linha::nova("ddd", "65")],
    );
    let lab = No::collection(
        "Laboratório",
        vec![
            r("Resposta que demora", "GET", "{{eco}}/delay/3", "A linha do tempo mostra onde o tempo foi gasto.", &nada),
            r("Limite de tempo", "GET", "{{eco}}/delay/10", "Desiste depois de 2 segundos, de propósito.", &|r| r.ajustes.limite = 2.),
            r("Resposta aos poucos", "GET", "{{eco}}/drip?numbytes=20&duration=4", "O corpo aparece enquanto chega.", &|r| r.separar_query()),
            r("Redirecionamento", "GET", "{{eco}}/redirect/3", "Cada passo aparece na linha do tempo.", &nada),
            r("Imagem", "GET", "{{eco}}/image/png", "", &nada),
            r("Erro 404", "GET", "{{eco}}/status/404", "", &nada),
        ],
    );
    let github = com(
        No::collection(
            "GitHub",
            vec![
                r("Um repositório", "GET", "https://api.github.com/repos/{{dono}}/{{repo}}", "Sem token são 60 chamadas por hora.", &nada),
                r("Buscar repositórios", "GET", "https://api.github.com/search/repositories", "", &|r| r.params = vec![Linha::nova("q", "http client language:rust"), Linha::nova("sort", "stars"), Linha::nova("per_page", "5")]),
            ],
        ),
        vec![Linha::nova("dono", "rust-lang"), Linha::nova("repo", "rust")],
    );
    let publico = Ambiente::novo("Público", vec![Linha::nova("brasilApi", "https://brasilapi.com.br/api"), Linha::nova("eco", "https://httpbin.org"), Linha::segredo("senhaDeExemplo", "segredo")]);
    let local = Ambiente::novo("Local", vec![Linha::nova("brasilApi", "http://localhost:3000/api"), Linha::nova("eco", "http://localhost:8080"), Linha::segredo("senhaDeExemplo", "segredo")]);
    Arvore { collections: vec![comeco, lab, github], ativo: Some(publico.id.clone()), ambientes: vec![publico, local], ..Default::default() }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::nucleo::modelo::{Linha, Modo};

    fn pasta(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("conduit-ws-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn cria_tira_e_traz_de_volta() {
        let p = pasta("registro");
        let mut r = Registro::ler(&p).unwrap();
        assert!(r.lista().is_empty() && r.ativo().is_none());
        let Criado::Novo(a) = r.criar("Projeto Um", None).unwrap() else { panic!() };
        assert_eq!((a.id.as_str(), a.cor.as_str()), ("projeto-um", CORES[0]));
        assert!(r.criar(" projeto um", None).is_err() && r.criar("  ", None).is_err());
        let Criado::Novo(b) = r.criar("Projeto-Um!", None).unwrap() else { panic!() };
        assert_eq!(b.id, "projeto-um-2");
        // Abre, grava alguma coisa e tira da lista sem apagar.
        let conta = p.join("conta");
        let (mut d, _, _, copia) = abrir(&p, &a, &conta).unwrap();
        assert!(copia.is_none());
        d.gravar(&exemplos()).unwrap();
        assert_eq!(r.tirar(&a.id, false).unwrap(), None);
        assert_eq!(r.ativo().unwrap().id, b.id);
        assert!(matches!(r.criar("projeto um", None).unwrap(), Criado::Voltou(_)));
        let (_, arv, _, _) = abrir(&p, &r.achar("projeto-um").unwrap(), &conta).unwrap();
        assert_eq!(arv.total(), exemplos().total());
        // Duplicar não leva o segredo.
        let c = r.duplicar("projeto-um", "Cópia").unwrap();
        let (_, arv, _, copia) = abrir(&p, &c, &conta).unwrap();
        assert_eq!((arv.total(), arv.ambientes[0].valores[2].valor.as_str()), (exemplos().total(), ""));
        assert!(copia.unwrap().join("settings.yaml").is_file() && c.pasta.join(".conduit/versao").is_file());
        // Mandar para a lixeira move a pasta inteira.
        let l = r.tirar("copia", true).unwrap().unwrap();
        assert!(l.join("settings.yaml").is_file() && !c.pasta.exists());
        r.renomear("projeto-um", "Outro").unwrap();
        r.colorir("projeto-um", CORES[3]).unwrap();
        r.ordenar(&["projeto-um".into(), "projeto-um-2".into()]).unwrap();
        r.abrir("projeto-um-2").unwrap();
        let r = Registro::ler(&p).unwrap();
        assert_eq!((r.lista()[0].nome.as_str(), r.lista()[0].cor.as_str(), r.ativo().unwrap().id.as_str()), ("Outro", CORES[3], "projeto-um-2"));
        fs::remove_dir_all(p).unwrap();
    }

    #[test]
    fn registro_quebrado_e_pasta_que_mudou() {
        let p = pasta("quebrado");
        let mut r = Registro::ler(&p).unwrap();
        let (Criado::Novo(a) | Criado::Voltou(a)) = r.criar("Um", None).unwrap();
        fs::write(a.pasta.join("settings.yaml"), "schemaVersion: 1\n").unwrap();
        fs::write(p.join("workspaces.json"), "{quebrado").unwrap();
        let r = Registro::ler(&p).unwrap();
        assert_eq!(r.lista()[0].id, "um");
        assert!(fs::read_dir(&p).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("quebrado-")));
        let t = fs::read_to_string(p.join("workspaces.json")).unwrap().replace("workspaces/um", "sumiu/um").replace(CORES[0], "#4DA3FF");
        fs::write(p.join("workspaces.json"), t).unwrap();
        let r = Registro::ler(&p).unwrap();
        assert_eq!((r.lista()[0].pasta.clone(), r.lista()[0].cor.as_str()), (p.join("workspaces/um"), "#5aa9e6"));
        fs::remove_dir_all(p).unwrap();
    }

    #[test]
    fn arquivo_unico_antigo_e_copias() {
        let p = pasta("antigo");
        let mut r = Registro::ler(&p).unwrap();
        let (Criado::Novo(w) | Criado::Voltou(w)) = r.criar("Velho", None).unwrap();
        fs::write(w.pasta.join("tree.json"), r#"{"collections":[{"id":"col-1","type":"collection","name":"A","items":[{"id":"req-1","type":"request","name":"B","method":"GET","url":"x"}]}]}"#).unwrap();
        let (_, a, _, copia) = abrir(&p, &w, &p.join("conta")).unwrap();
        assert_eq!(a.total(), 1);
        assert!(w.pasta.join("tree.json.migrado").is_file() && copia.unwrap().join("tree.json").is_file());
        fs::create_dir_all(p.join("copias/velho-b-20260101-000000")).unwrap();
        for _ in 0..7 {
            guardar_copia(&p, &w).unwrap();
        }
        assert_eq!(fs::read_dir(p.join("copias")).unwrap().count(), COPIAS + 1);
        fs::remove_dir_all(p).unwrap();
    }

    #[test]
    fn traz_uma_pasta_de_fora() {
        let p = pasta("fora");
        let fora = p.join("repo/Minha API");
        fs::create_dir_all(&fora).unwrap();
        let mut r = Registro::ler(&p.join("raiz")).unwrap();
        assert!(r.trazer(&fora).is_err());
        fs::write(fora.join("settings.yaml"), "schemaVersion: 1\n").unwrap();
        let w = r.trazer(&fora).unwrap();
        assert_eq!((w.id.as_str(), w.nome.as_str()), ("minha-api", "Minha API"));
        assert!(r.trazer(&fora).is_err());
        assert_eq!(r.tirar("minha-api", true).unwrap(), None);
        assert!(fora.join("settings.yaml").is_file());
        fs::remove_dir_all(p).unwrap();
    }

    #[test]
    fn rascunho_volta() {
        let p = pasta("rascunho");
        let mut r = Request::novo("POST", "http://a");
        r.corpo = Corpo::novo(Modo::Json, "{}");
        r.headers = vec![Linha::nova("a", "b").desligada(true)];
        r.ajustes.conferir = false;
        let m: Rascunhos = [("req-1".to_owned(), r), ("req-2".to_owned(), Request::novo("GET", ""))].into();
        gravar_rascunhos(&p, &m).unwrap();
        let volta = ler_rascunhos(&p);
        assert!(volta["req-1"].retrato() == m["req-1"].retrato() && volta["req-2"].retrato() == m["req-2"].retrato());
        gravar_rascunhos(&p, &Rascunhos::new()).unwrap();
        assert!(ler_rascunhos(&p).is_empty() && !arquivo_de_rascunhos(&p).exists());
        fs::remove_dir_all(p).unwrap();
    }
}
