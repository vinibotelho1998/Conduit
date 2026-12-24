//! Os arquivos de um servidor: navegar, ver, editar, baixar e enviar.
use super::{Conduit, abas::Conteudo, escrita::{Folha, por_cursor}};
use crate::nucleo::sftp::{self, Conexao, Entrada, Especie, Falha, Pergunta, Segredo, destino_livre, juntar, mostrar, nome_de, pai, parado};
use base::{
    codigo::Linguagem,
    cor::com_alfa,
    icones::{self, Icone},
    moldura::{self, ComMoldura, Dialogo, Escolher, Pedir},
    pecas::{self, Botao, Campo, Corte, Item, Janela, TomDoRecado, escrever, escrever_fim, menu_de_contexto, menu_do_botao, rodape, vazio},
    processo::Parar,
    sistema,
    tema::{cores, media, mono, normal},
    texto::{data_e_hora, faz, milhar, plural, tamanho},
};
use egui::{Align, Context, CursorIcon, Id, Key, Layout, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Coluna {
    #[default]
    Nome,
    Tamanho,
    Quando,
}

enum Estado {
    Abrindo(Parar),
    Ligado(Conexao),
    Fora { motivo: String, detalhe: String, trocada: Option<String> },
}

pub struct Tela {
    pub perfil: sftp::Perfil,
    pub pasta: String,
    estado: Estado,
    entradas: Vec<Entrada>,
    visiveis: Vec<usize>,
    refazer: bool,
    pub escolhidas: BTreeSet<String>,
    ancora: Option<usize>,
    cursor: Option<usize>,
    ir: bool,
    ordem: (Coluna, bool),
    ocultos: bool,
    busca: String,
    lendo: bool,
    /// Sobe a cada pasta pedida, para uma resposta atrasada não tomar o lugar.
    vez: u64,
    antes: Vec<String>,
    adiante: Vec<String>,
    espaco: Option<(u64, u64)>,
    caminho: Option<String>,
    ficha: sftp::Ficha,
}

impl Tela {
    pub fn ligado(&self) -> bool {
        matches!(&self.estado, Estado::Ligado(c) if c.aberta())
    }
    pub fn fechar(&mut self) {
        match &self.estado {
            Estado::Abrindo(p) => p.agora(),
            Estado::Ligado(c) => c.fechar(),
            Estado::Fora { .. } => {}
        }
    }
    fn conexao(&self) -> Option<Conexao> {
        if let Estado::Ligado(c) = &self.estado { Some(c.clone()) } else { None }
    }

    fn montar(&mut self) {
        if !std::mem::take(&mut self.refazer) {
            return;
        }
        let q = base::texto::sem_acento(self.busca.trim());
        let e = &self.entradas;
        self.visiveis = (0..e.len()).filter(|i| (self.ocultos || !e[*i].nome.starts_with('.')) && (q.is_empty() || base::texto::sem_acento(&mostrar(&e[*i].nome)).contains(&q))).collect();
        let (coluna, desce) = self.ordem;
        self.visiveis.sort_by(|a, b| {
            let (a, b) = (&e[*a], &e[*b]);
            let nome = || natural(&a.nome).cmp(&natural(&b.nome));
            let o = match coluna {
                Coluna::Nome => nome(),
                Coluna::Tamanho => a.atributos.tamanho.cmp(&b.atributos.tamanho).then_with(nome),
                Coluna::Quando => a.atributos.quando.cmp(&b.atributos.quando).then_with(nome),
            };
            // Pastas sempre em cima, seja qual for a ordem.
            b.pasta().cmp(&a.pasta()).then(if desce { o.reverse() } else { o })
        });
        self.cursor = None;
        self.ancora = None;
    }

    fn marcadas(&self) -> Vec<Entrada> {
        self.entradas.iter().filter(|e| self.escolhidas.contains(&e.nome)).cloned().collect()
    }
}

/// `arquivo10` depois de `arquivo9`, sem ligar para maiúscula e acento.
fn natural(t: &str) -> Vec<(u64, String)> {
    let t = base::texto::sem_acento(t);
    let mut v: Vec<(u64, String)> = vec![(0, String::new())];
    let mut numero = String::new();
    for c in t.chars() {
        if c.is_ascii_digit() {
            numero.push(c);
        } else {
            if !numero.is_empty() {
                v.push((numero.parse().unwrap_or(u64::MAX), String::new()));
                numero.clear();
            }
            v.last_mut().unwrap().1.push(c);
        }
    }
    if !numero.is_empty() {
        v.push((numero.parse().unwrap_or(u64::MAX), String::new()));
    }
    v
}

fn icone_de(e: &Entrada) -> Icone {
    if e.quebrado {
        return Icone::Alerta;
    }
    match e.especie {
        Especie::Pasta => Icone::Pasta,
        Especie::Outro => Icone::Ponto,
        Especie::Arquivo => {
            let n = e.nome.to_lowercase();
            let ext = n.rsplit('.').next().unwrap_or_default();
            if ["png", "jpg", "jpeg", "gif", "webp", "svg", "ico"].contains(&ext) {
                Icone::Imagem
            } else if Linguagem::do_arquivo(&n).is_some() {
                Icone::ArquivoCodigo
            } else if ["txt", "log", "md", "csv", "conf", "cfg", "ini"].contains(&ext) {
                Icone::ArquivoTexto
            } else {
                Icone::Arquivo
            }
        }
    }
}

// ---- transferências ----

#[derive(Default)]
struct Andou {
    feito: u64,
    total: u64,
    arquivos: (usize, usize),
    agora: String,
}

struct Transferencia {
    id: u64,
    nome: String,
    sobe: bool,
    parar: Parar,
    andou: Arc<Mutex<Andou>>,
    inicio: Instant,
}

#[derive(Default)]
pub struct Transferencias {
    lista: Vec<Transferencia>,
}

impl Transferencias {
    pub fn andando(&self) -> usize {
        self.lista.len()
    }
}

enum Fim {
    Certo { arquivos: usize, onde: Option<PathBuf> },
    Parado,
    Erro { motivo: String, arquivos: usize },
}

impl Conduit {
    fn arquivos_de(&mut self, chave: u64) -> Option<&mut Tela> {
        self.abas.iter_mut().find(|a| a.chave == chave).and_then(|a| if let Conteudo::Arquivos(t) = &mut a.c { Some(&mut **t) } else { None })
    }

    /// Com `reusar`, vai para a aba que já estiver aberta neste servidor.
    pub fn abrir_servidor(&mut self, id: &str, reusar: bool, pasta: Option<&str>) {
        if reusar && let Some(c) = self.abas.iter().find(|a| matches!(&a.c, Conteudo::Arquivos(t) if t.perfil.id == id)).map(|a| a.chave) {
            self.atual = c;
            if self.arquivos_de(c).is_some_and(|t| !t.ligado() && !matches!(t.estado, Estado::Abrindo(_))) {
                self.conectar(c, None);
            }
            return;
        }
        let Some(perfil) = self.perfil(id) else { return };
        let restaurada = pasta.is_some();
        let t = Tela {
            perfil,
            pasta: pasta.unwrap_or_default().into(),
            estado: Estado::Fora { motivo: String::new(), detalhe: String::new(), trocada: None },
            entradas: vec![],
            visiveis: vec![],
            refazer: true,
            escolhidas: BTreeSet::new(),
            ancora: None,
            cursor: None,
            ir: false,
            ordem: (Coluna::Nome, false),
            ocultos: false,
            busca: String::new(),
            lendo: false,
            vez: 0,
            antes: vec![],
            adiante: vec![],
            espaco: None,
            caminho: None,
            ficha: Default::default(),
        };
        let c = self.por_aba(Conteudo::Arquivos(Box::new(t)));
        // Uma aba que voltou da última vez não conecta sozinha.
        if !restaurada {
            self.conectar(c, None);
        }
    }

    fn conectar(&mut self, chave: u64, confiar: Option<String>) {
        let Some(w) = &self.ws else { return };
        let (cofre, conhecidos) = (w.cofre(&self.conta), w.w.pasta.join(".secrets/known_hosts"));
        let ponta = self.tarefas.ponta();
        let Some(t) = self.arquivos_de(chave) else { return };
        let parar = Parar::default();
        t.estado = Estado::Abrindo(parar.clone());
        let (perfil, pasta) = (t.perfil.clone(), t.pasta.clone());
        self.tarefas.fazer(
            move || {
                let g = cofre.ler().unwrap_or_default();
                let s = |o: &str| g.get(&perfil.no_cofre(o)).cloned().unwrap_or_default();
                let perfil_da_pergunta = perfil.clone();
                let mut perguntar = |p: Pergunta| {
                    let (tx, rx) = mpsc::channel();
                    let quem = perfil_da_pergunta.clone();
                    ponta.contar(move |a| a.perguntar_do_ssh(quem, p, tx));
                    loop {
                        if parar.pedido() {
                            return None;
                        }
                        match rx.recv_timeout(Duration::from_millis(100)) {
                            Ok(r) => return r,
                            Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => return None,
                        }
                    }
                };
                let c = Conexao::abrir(&perfil, &conhecidos, (&s("senha"), &s("frase")), confiar.as_deref(), &mut perguntar, &parar)?;
                let inicio = if pasta.is_empty() { c.inicio(&perfil.raiz) } else { pasta };
                Ok::<_, Falha>((c, inicio))
            },
            move |a, r| {
                let Some(t) = a.arquivos_de(chave) else {
                    // A aba fechou enquanto conectava.
                    if let Ok((c, _)) = r {
                        c.fechar();
                    }
                    return;
                };
                match r {
                    Ok((c, inicio)) => {
                        t.ficha = c.ficha();
                        t.estado = Estado::Ligado(c);
                        a.ir_para_pasta(chave, &inicio, false);
                    }
                    Err(f) => {
                        let motivo = f.to_string();
                        t.estado = match f {
                            Falha::ChaveTrocada { digital } => Estado::Fora { motivo, detalhe: "Pode ser que o servidor foi refeito, ou que alguém está no meio do caminho. Só confie se você sabe que ele mudou.".into(), trocada: Some(digital) },
                            Falha::Outra { detalhe, .. } => Estado::Fora { motivo, detalhe, trocada: None },
                            Falha::Parado => Estado::Fora { motivo, detalhe: String::new(), trocada: None },
                        };
                    }
                }
            },
        );
    }

    fn perguntar_do_ssh(&mut self, perfil: sftp::Perfil, p: Pergunta, responder: Sender<Option<String>>) {
        match p {
            Pergunta::Confiar { tipo, digital } => self.mostrar(
                moldura::Pergunta::nova("Primeira vez neste servidor", format!("{} se apresentou com esta chave {tipo}. Confira com quem cuida dele, se puder. Depois de confiar, só pergunto de novo se ela mudar.", perfil.rotulo()), "Confiar").itens([digital]).sim(move |_: &mut Self, _| drop(responder.send(Some("sim".into())))),
            ),
            Pergunta::Segredo { de, texto, recusado } => {
                let (titulo, rotulo) = match de {
                    Segredo::Senha => ("Senha do servidor", "Senha"),
                    Segredo::Frase => ("Frase da chave", "Frase"),
                    Segredo::Codigo => ("O servidor quer confirmar", "Resposta"),
                };
                let mut t = if recusado { "Não foi aceita. Tente de novo.\n".to_owned() } else { String::new() };
                t.push_str(&if de == Segredo::Codigo && !texto.trim().is_empty() { texto } else { perfil.rotulo() });
                let mut d = Pedir::novo(titulo, rotulo, "Continuar").icone(Icone::Chave).texto(t).segredo();
                if de != Segredo::Codigo {
                    d = d.caixa("Guardar no cofre deste computador", false);
                }
                self.mostrar(d.pronto(move |a: &mut Self, t, guardar| {
                    if guardar {
                        a.guardar_no_cofre(vec![(perfil.no_cofre(if de == Segredo::Senha { "senha" } else { "frase" }), t.clone())]);
                    }
                    drop(responder.send(Some(t)));
                }));
            }
        }
    }

    fn ir_para_pasta(&mut self, chave: u64, pasta: &str, lembrar: bool) {
        let Some(t) = self.arquivos_de(chave) else { return };
        let Some(c) = t.conexao() else { return };
        t.lendo = true;
        t.vez += 1;
        let (vez, pasta) = (t.vez, pasta.to_owned());
        let destino = pasta.clone();
        self.tarefas.fazer(
            move || {
                let l = c.listar(&destino);
                let e = l.is_ok().then(|| c.espaco(&destino)).flatten();
                (l, e, c.aberta())
            },
            move |a, (r, espaco, aberta)| {
                let Some(t) = a.arquivos_de(chave).filter(|t| t.vez == vez) else { return };
                t.lendo = false;
                match r {
                    Ok(v) => {
                        if lembrar && t.pasta != pasta && !t.pasta.is_empty() {
                            t.antes.push(std::mem::take(&mut t.pasta));
                            t.adiante.clear();
                        }
                        if t.pasta != pasta {
                            t.escolhidas.clear();
                            t.busca.clear();
                            t.ir = true;
                        }
                        t.pasta = pasta;
                        t.espaco = espaco;
                        t.escolhidas.retain(|n| v.iter().any(|e| e.nome == *n));
                        t.entradas = v;
                        t.refazer = true;
                        a.guardar_logo();
                    }
                    Err(e) if aberta => a.dizer_erro("", &format!("{e:#}")),
                    Err(_) => t.estado = Estado::Fora { motivo: "A conexão caiu.".into(), detalhe: String::new(), trocada: None },
                }
            },
        );
    }

    fn reler_pasta(&mut self, chave: u64) {
        if let Some(p) = self.arquivos_de(chave).map(|t| t.pasta.clone()) {
            self.ir_para_pasta(chave, &p, false);
        }
    }

    /// Faz algo no servidor fora da janela, e relê a pasta no fim.
    fn no_servidor(&mut self, chave: u64, f: impl FnOnce(&Conexao) -> anyhow::Result<()> + Send + 'static) {
        let Some(c) = self.arquivos_de(chave).and_then(|t| t.conexao()) else { return };
        self.tarefas.fazer(
            move || f(&c),
            move |a, r| {
                if let Err(e) = r {
                    a.dizer_erro("", &format!("{e:#}"));
                }
                a.reler_pasta(chave);
            },
        );
    }

    fn transferir(&mut self, chave: u64, nome: String, sobe: bool, f: impl FnOnce(&Conexao, &Parar, &Mutex<Andou>) -> (Fim, usize) + Send + 'static) {
        let Some(c) = self.arquivos_de(chave).and_then(|t| t.conexao()) else { return };
        let id = self.nova_chave();
        let (parar, andou) = (Parar::default(), Arc::new(Mutex::new(Andou::default())));
        self.transferencias.lista.push(Transferencia { id, nome: nome.clone(), sobe, parar: parar.clone(), andou: andou.clone(), inicio: Instant::now() });
        self.tarefas.fazer(
            move || f(&c, &parar, &andou),
            move |a, (fim, puladas)| {
                a.transferencias.lista.retain(|t| t.id != id);
                let extra = if puladas > 0 { format!(" {} não eram arquivos comuns e ficaram de fora.", milhar(puladas)) } else { String::new() };
                match fim {
                    Fim::Certo { arquivos, onde } => {
                        let t = format!("{}: {}.{extra}", if sobe { "Enviado" } else { "Baixado" }, if arquivos == 1 { nome } else { plural(arquivos, "arquivo", "arquivos") });
                        match onde {
                            Some(p) => a.dizer_com(TomDoRecado::Certo, t, "Mostrar", move |_| { let _ = sistema::mostrar_na_pasta(&p); }),
                            None => a.dizer(TomDoRecado::Certo, t),
                        }
                    }
                    Fim::Parado => a.dizer(TomDoRecado::Info, "Transferência cancelada."),
                    Fim::Erro { motivo, arquivos } => a.dizer_erro(&if arquivos > 0 { format!("Parou depois de {}", plural(arquivos, "arquivo", "arquivos")) } else { String::new() }, &motivo),
                }
                if sobe {
                    a.reler_pasta(chave);
                }
            },
        );
    }

    fn baixar(&mut self, chave: u64, quais: Vec<Entrada>, destino: PathBuf) {
        let nome = if quais.len() == 1 { mostrar(&quais[0].nome) } else { plural(quais.len(), "item", "itens") };
        self.transferir(chave, nome, false, move |c, parar, andou| {
            let mut fila: Vec<(String, PathBuf, u64)> = Vec::new();
            let mut puladas = 0;
            let mut primeiro = None;
            let r = (|| -> anyhow::Result<()> {
                for e in &quais {
                    let raiz = destino_livre(&destino, &e.nome);
                    primeiro.get_or_insert(raiz.clone());
                    if !e.pasta() {
                        if e.especie == Especie::Arquivo { fila.push((e.caminho.clone(), raiz, e.atributos.tamanho)) } else { puladas += 1 }
                        continue;
                    }
                    std::fs::create_dir_all(&raiz)?;
                    for (rel, x) in c.percorrer(&e.caminho, parar)? {
                        let local = rel.split('/').fold(raiz.clone(), |p, n| p.join(sftp::nome_local(n)));
                        if x.pasta() {
                            if x.elo.is_none() { std::fs::create_dir_all(&local)? } else { puladas += 1 }
                        } else if x.especie == Especie::Arquivo && !x.quebrado {
                            fila.push((x.caminho, local, x.atributos.tamanho));
                        } else {
                            puladas += 1;
                        }
                    }
                }
                Ok(())
            })();
            let feitos = correr(r, &fila, andou, |(de, para, _), conta| c.baixar(de, para, parar, conta), |f| f.2, |f| nome_de(&f.0).to_owned());
            (fechar(feitos, primeiro), puladas)
        });
    }

    fn enviar_arquivos(&mut self, chave: u64, quais: Vec<PathBuf>) {
        let Some(t) = self.arquivos_de(chave) else { return };
        if !t.ligado() {
            return;
        }
        let nomes: Vec<String> = quais.iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
        let repetidos: Vec<&String> = nomes.iter().filter(|n| t.entradas.iter().any(|e| e.nome == **n)).collect();
        if repetidos.is_empty() {
            self.enviar_ja(chave, quais, false);
            return;
        }
        let texto = if repetidos.len() == 1 { format!("{} já existe nesta pasta do servidor.", repetidos[0]) } else { format!("{} já existem nesta pasta do servidor.", plural(repetidos.len(), "item", "itens")) };
        self.mostrar(Escolher::novo("Já existe no servidor", texto, &[("Substituir", "O que está lá é trocado. Numa pasta, só os arquivos com o mesmo nome."), ("Manter os dois", "O novo ganha um número no nome.")], "Enviar", move |a: &mut Self, i| a.enviar_ja(chave, quais, i == 1)).icone(Icone::Alerta));
    }

    fn enviar_ja(&mut self, chave: u64, quais: Vec<PathBuf>, manter: bool) {
        let Some(t) = self.arquivos_de(chave) else { return };
        let (pasta, tem): (String, BTreeSet<String>) = (t.pasta.clone(), t.entradas.iter().map(|e| e.nome.clone()).collect());
        let nome = if quais.len() == 1 { quais[0].file_name().unwrap_or_default().to_string_lossy().into_owned() } else { plural(quais.len(), "item", "itens") };
        self.transferir(chave, nome, true, move |c, parar, andou| {
            let mut fila: Vec<(PathBuf, String, u64)> = Vec::new();
            let mut puladas = 0;
            let r = (|| -> anyhow::Result<()> {
                for p in &quais {
                    let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let livre = if manter && tem.contains(&n) {
                        let (ramo, fim) = n.rsplit_once('.').filter(|(r, _)| !r.is_empty()).map_or((n.as_str(), String::new()), |(r, f)| (r, format!(".{f}")));
                        (2..).map(|i| format!("{ramo} ({i}){fim}")).find(|x| !tem.contains(x)).unwrap()
                    } else {
                        n
                    };
                    let raiz = juntar(&pasta, &livre);
                    let mut pilha = vec![(p.clone(), raiz)];
                    while let Some((local, remoto)) = pilha.pop() {
                        anyhow::ensure!(!parar.pedido(), Falha::Parado);
                        let m = std::fs::symlink_metadata(&local)?;
                        if m.is_dir() {
                            // Se ela já existe lá, o que há dentro se mistura.
                            if c.ver(&remoto).is_err() {
                                c.criar_pasta(&remoto)?;
                            }
                            for f in std::fs::read_dir(&local)?.flatten() {
                                pilha.push((f.path(), juntar(&remoto, &f.file_name().to_string_lossy())));
                            }
                        } else if local.is_file() {
                            fila.push((local.clone(), remoto, std::fs::metadata(&local)?.len()));
                        } else {
                            puladas += 1;
                        }
                    }
                }
                Ok(())
            })();
            let feitos = correr(r, &fila, andou, |(de, para, _), conta| c.enviar(de, para, parar, conta), |f| f.2, |f| nome_de(&f.1).to_owned());
            (fechar(feitos, None), puladas)
        });
    }

    /// Arquivos largados na janela, com uma aba de servidor à vista, sobem.
    pub fn soltar_no_servidor(&mut self, quais: &[PathBuf]) -> bool {
        let chave = self.atual;
        let ligado = self.arquivos_de(chave).is_some_and(|t| t.ligado());
        if ligado {
            self.enviar_arquivos(chave, quais.to_vec());
        }
        ligado
    }

    fn apagar_do_servidor(&mut self, chave: u64, quais: Vec<Entrada>) {
        let nomes: Vec<String> = quais.iter().map(|e| mostrar(&e.nome)).collect();
        let pastas = quais.iter().filter(|e| e.pasta() && e.elo.is_none()).count();
        let texto = if pastas > 0 { "Apaga de vez no servidor, com tudo o que há dentro das pastas. Lá não existe lixeira." } else { "Apaga de vez no servidor. Lá não existe lixeira." };
        self.mostrar(moldura::Pergunta::nova(if nomes.len() == 1 { format!("Apagar {}", nomes[0]) } else { format!("Apagar {}", plural(nomes.len(), "item", "itens")) }, texto, "Apagar").perigo().itens(nomes).sim(move |a: &mut Self, _| {
            a.no_servidor(chave, move |c| {
                for e in &quais {
                    c.apagar(e, &Parar::default(), &mut |_| {})?;
                }
                Ok(())
            });
        }));
    }

    /// Abre um arquivo de texto para ver e editar. O que não é texto só se baixa.
    fn abrir_remoto(&mut self, chave: u64, e: &Entrada) {
        const TETO: usize = 1 << 20;
        let Some(c) = self.arquivos_de(chave).and_then(|t| t.conexao()) else { return };
        let (e, caminho) = (e.clone(), e.caminho.clone());
        self.tarefas.fazer(
            move || {
                let antes = c.ver(&caminho)?;
                let (b, mais) = c.espiar(&caminho, TETO)?;
                anyhow::Ok((antes, b, mais))
            },
            move |a, r| match r {
                Ok((antes, b, mais)) => match String::from_utf8(b) {
                    Ok(t) if !t.contains('\0') => {
                        // Volta para o disco do mesmo jeito que veio.
                        let crlf = t.contains("\r\n");
                        let t = if crlf { t.replace("\r\n", "\n") } else { t };
                        a.mostrar(Remoto { chave, nome: mostrar(&e.nome), caminho: e.caminho, original: t.clone(), texto: t, antes: (antes.quando, antes.tamanho), crlf, cortado: mais, gravando: Arc::default() });
                    }
                    _ => {
                        let nome = mostrar(&e.nome);
                        a.dizer_com(TomDoRecado::Info, format!("{nome} não é texto."), "Baixar", move |a: &mut Self| a.baixar(chave, vec![e], pasta_de_downloads()));
                    }
                },
                Err(e) => a.dizer_erro("", &format!("{e:#}")),
            },
        );
    }

    fn permissoes(&mut self, chave: u64, e: &Entrada) {
        let caminho = e.caminho.clone();
        self.mostrar(Pedir::novo(format!("Permissões de {}", mostrar(&e.nome)), "Em três números", "Aplicar").icone(Icone::Cadeado).texto("Dono, grupo e os outros. 644 deixa todos lerem e só o dono escrever, 755 também deixa executar.").valor(format!("{:o}", e.atributos.modo & 0o7777)).conferir(|t| u32::from_str_radix(t.trim(), 8).ok().filter(|n| *n <= 0o7777).is_none().then(|| "De 000 a 777, só com algarismos de 0 a 7.".into())).pronto(move |a: &mut Self, t, _| {
            let modo = u32::from_str_radix(t.trim(), 8).unwrap_or(0o644);
            a.no_servidor(chave, move |c| c.mudar_modo(&caminho, modo));
        }));
    }

    // ---- desenho ----

    pub fn ver_arquivos(&mut self, ui: &mut Ui, onde: Rect, chave: u64, t: &mut Tela) {
        let c = cores();
        if let Estado::Ligado(x) = &t.estado
            && !x.aberta()
        {
            t.estado = Estado::Fora { motivo: "A conexão caiu.".into(), detalhe: String::new(), trocada: None };
        }
        match &t.estado {
            Estado::Abrindo(p) => {
                pecas::dentro(ui, onde, |ui| {
                    vazio(ui, Icone::Disco, &format!("Conectando em {}", t.perfil.nome), &t.perfil.rotulo(), |ui| {
                        pecas::girando(ui, 22.);
                        ui.add_space(6.);
                        if Botao::novo("Cancelar").leve().ver(ui).clicked() {
                            p.agora();
                        }
                    });
                });
                return;
            }
            Estado::Fora { motivo, detalhe, trocada } => {
                let (nome, texto) = if motivo.is_empty() { (t.perfil.nome.as_str(), t.perfil.rotulo()) } else { (motivo.as_str(), detalhe.clone()) };
                pecas::dentro(ui, onde, |ui| {
                    vazio(ui, if motivo.is_empty() { Icone::Disco } else { Icone::NuvemFora }, nome, &texto, |ui| {
                        if let Some(d) = trocada {
                            pecas::paragrafo_copiavel(ui, d.clone(), mono(12.), c.suave);
                            if Botao::novo("Confiar na chave nova").perigo().ver(ui).clicked() {
                                let d = d.clone();
                                self.logo(move |a| a.conectar(chave, Some(d)));
                            }
                        } else if Botao::novo("Conectar").icone(Icone::Elo).principal().ver(ui).clicked() {
                            self.logo(move |a| a.conectar(chave, None));
                        }
                        if Botao::novo("Editar o servidor").leve().ver(ui).clicked() {
                            let id = t.perfil.id.clone();
                            self.editar_servidor(Some(&id));
                        }
                    });
                });
                return;
            }
            Estado::Ligado(_) => {}
        }
        t.montar();
        let mut corte = Corte(onde);
        self.barra_de_arquivos(ui, corte.topo(48., 0.).shrink2(vec2(10., 7.)), chave, t);
        let pe = corte.base(30., 0.);
        if !self.transferencias.lista.is_empty() {
            let r = corte.base((self.transferencias.lista.len().min(4) * 42) as f32 + 8., 0.);
            self.ver_transferencias(ui, r);
        }
        self.cabeca_da_lista(ui, corte.topo(30., 0.), t);
        self.lista_de_arquivos(ui, corte.0, chave, t);
        self.pe_de_arquivos(ui, pe, t);
    }

    fn barra_de_arquivos(&mut self, ui: &mut Ui, r: Rect, chave: u64, t: &mut Tela) {
        let c = cores();
        let mut ir: Option<(String, bool)> = None;
        pecas::em_fila(ui, r, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            if Botao::so_icone(Icone::FlechaEsquerda, "Voltar").leve().desligado_se(t.antes.is_empty().then_some("Não há para onde voltar")).ver(ui).clicked()
                && let Some(p) = t.antes.pop()
            {
                t.adiante.push(t.pasta.clone());
                ir = Some((p, false));
            }
            if Botao::so_icone(Icone::FlechaDireita, "Avançar").leve().desligado_se(t.adiante.is_empty().then_some("Não há para onde avançar")).ver(ui).clicked()
                && let Some(p) = t.adiante.pop()
            {
                t.antes.push(t.pasta.clone());
                ir = Some((p, false));
            }
            if Botao::so_icone(Icone::FlechaCima, "Pasta de cima").leve().desligado_se((t.pasta == "/").then_some("Já é a raiz")).ver(ui).clicked() {
                ir = Some((pai(&t.pasta).into(), true));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                let b = Botao::so_icone(Icone::OpcoesEmPe, "Mais ações").leve().ver(ui);
                menu_do_botao(&b, 240., |m| {
                    if m.item(Icone::PastaMais, "Nova pasta") {
                        let pasta = t.pasta.clone();
                        self.mostrar(Pedir::novo("Nova pasta", "Nome", "Criar").icone(Icone::PastaMais).conferir(nome_ruim).pronto(move |a: &mut Self, n, _| a.no_servidor(chave, move |c| c.criar_pasta(&juntar(&pasta, n.trim())))));
                    }
                    if m.item(Icone::ArquivoTexto, "Novo arquivo") {
                        let pasta = t.pasta.clone();
                        self.mostrar(Pedir::novo("Novo arquivo", "Nome", "Criar").icone(Icone::ArquivoTexto).conferir(nome_ruim).pronto(move |a: &mut Self, n, _| a.no_servidor(chave, move |c| c.criar_arquivo(&juntar(&pasta, n.trim())))));
                    }
                    if m.item(Icone::Pasta, "Enviar uma pasta") {
                        self.escolher_para_enviar(chave, true);
                    }
                    m.separar();
                    if m.com(Item::novo(Icone::Olho, "Mostrar os ocultos").marcado(t.ocultos)) {
                        t.ocultos = !t.ocultos;
                        t.refazer = true;
                    }
                    if m.com(Item::novo(Icone::Atualizar, "Ler de novo").atalho("F5")) {
                        ir = Some((t.pasta.clone(), false));
                    }
                    m.separar();
                    if m.item(Icone::NuvemFora, "Desconectar") {
                        t.fechar();
                    }
                });
                if Botao::novo("Enviar arquivos").icone(Icone::Enviar).principal().ver(ui).clicked() {
                    self.escolher_para_enviar(chave, false);
                }
                let marcadas = t.marcadas();
                if !marcadas.is_empty() && Botao::novo("Baixar").icone(Icone::Baixar).contador((marcadas.len() > 1).then_some(marcadas.len())).ver(ui).clicked() {
                    self.logo(move |a| a.baixar(chave, marcadas, pasta_de_downloads()));
                }
                if Campo::busca(&mut t.busca, "Filtrar").largura(150.).limpavel().ver(ui).changed() {
                    t.refazer = true;
                }
                ui.add_space(4.);
                // O caminho em pedaços, ou um campo para escrever onde ir.
                let livre = ui.available_rect_before_wrap();
                let id = Id::unique(("caminho", chave));
                if let Some(x) = &mut t.caminho {
                    let saiu = pecas::dentro(ui, livre, |ui| Campo::novo(x, "/caminho").mono().largura(livre.width()).id(id).ver(ui).lost_focus());
                    if saiu {
                        if moldura::entrou(ui) {
                            ir = Some((sftp::arrumado(x), true));
                        }
                        t.caminho = None;
                    }
                    return;
                }
                ui.painter().rect_filled(livre, 9, com_alfa(c.realce, 0.7));
                let fundo = ui.interact(livre, id.with("fundo"), Sense::click()).on_hover_cursor(CursorIcon::Text);
                let mut partes = vec![("/".to_owned(), "/".to_owned())];
                let mut soma = String::new();
                for p in t.pasta.split('/').filter(|p| !p.is_empty()) {
                    soma = format!("{soma}/{p}");
                    partes.push((mostrar(p), soma.clone()));
                }
                // Num caminho comprido, o fim é o que interessa.
                let larguras: Vec<f32> = partes.iter().map(|p| ui.painter().layout_no_wrap(p.0.clone(), media(13.), c.texto).size().x.min(180.) + 20.).collect();
                let mut de = 0;
                while de + 1 < partes.len() && larguras[de..].iter().sum::<f32>() > livre.width() - 50. {
                    de += 1;
                }
                let mut x = livre.left() + 8.;
                for (i, (nome, caminho)) in partes.iter().enumerate().skip(de) {
                    let q = Rect::from_min_size(pos2(x, livre.top()), vec2(larguras[i] - 8., livre.height()));
                    let resp = ui.interact(q, id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    let ultimo = i + 1 == partes.len();
                    let g = pecas::cortado(ui.painter(), nome, media(13.), if ultimo || resp.hovered() { c.texto } else { c.suave }, 180.);
                    ui.painter().galley(pos2(q.left() + 4., q.center().y - g.size().y / 2.), g, c.texto);
                    x = q.right() + 2.;
                    if !ultimo && i > 0 {
                        icones::pintar(ui.painter(), Rect::from_min_size(pos2(x - 2., livre.top()), vec2(9., livre.height())), Icone::SetaDireita, 9., c.apagado);
                        x += 6.;
                    }
                    if resp.clicked() && !ultimo {
                        ir = Some((caminho.clone(), true));
                    }
                }
                if t.lendo {
                    let g = Rect::from_center_size(pos2(livre.right() - 16., livre.center().y), vec2(16., 16.));
                    pecas::dentro(ui, g, |ui| pecas::girando(ui, 16.));
                }
                if fundo.clicked() {
                    t.caminho = Some(t.pasta.clone());
                    por_cursor(ui.ctx(), id, t.pasta.chars().count());
                }
            });
        });
        if ui.input(|i| i.key_pressed(Key::F5)) {
            ir = Some((t.pasta.clone(), false));
        }
        if let Some((p, lembrar)) = ir {
            self.logo(move |a| a.ir_para_pasta(chave, &p, lembrar));
        }
    }

    fn escolher_para_enviar(&mut self, chave: u64, pasta: bool) {
        self.tarefas.fazer(
            move || if pasta { sistema::escolher::pasta("Escolher a pasta para enviar", None).into_iter().collect() } else { sistema::escolher::arquivos("Escolher o que enviar", None, &[]) },
            move |a, v: Vec<PathBuf>| {
                if !v.is_empty() {
                    a.enviar_arquivos(chave, v);
                }
            },
        );
    }

    fn cabeca_da_lista(&mut self, ui: &mut Ui, r: Rect, t: &mut Tela) {
        let c = cores();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1., c.linha));
        ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1., com_alfa(c.linha, 0.7)));
        let [nome, tam, quando, _] = colunas(r);
        for (q, col, texto, fim) in [(nome, Coluna::Nome, "Nome", false), (tam, Coluna::Tamanho, "Tamanho", true), (quando, Coluna::Quando, "Mudou", false)] {
            if q.width() < 10. {
                continue;
            }
            let resp = ui.interact(q, Id::unique(("coluna", texto)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ColumnHeader, true, texto));
            let cor = if t.ordem.0 == col || resp.hovered() { c.texto } else { c.apagado };
            let x = if fim { escrever_fim(ui.painter(), q, texto, media(12.), cor) - 16. } else { escrever(ui.painter(), q, texto, media(12.), cor) + 4. };
            if t.ordem.0 == col {
                icones::pintar(ui.painter(), Rect::from_min_size(pos2(x, q.top()), vec2(12., q.height())), if t.ordem.1 { Icone::SetaBaixo } else { Icone::SetaCima }, 10., c.suave);
            }
            if resp.clicked() {
                t.ordem = (col, if t.ordem.0 == col { !t.ordem.1 } else { col != Coluna::Nome });
                t.refazer = true;
            }
        }
    }

    fn lista_de_arquivos(&mut self, ui: &mut Ui, onde: Rect, chave: u64, t: &mut Tela) {
        let c = cores();
        let id = Id::unique(("lista de arquivos", chave));
        if t.visiveis.is_empty() {
            let (n, x) = if t.lendo { ("Lendo a pasta", "") } else if !t.busca.trim().is_empty() { ("Nada encontrado", "Nenhum nome desta pasta combina.") } else if t.entradas.is_empty() { ("Pasta vazia", "Arraste arquivos para cá, ou use Enviar arquivos.") } else { ("Só há itens ocultos aqui", "Mostre os ocultos no menu.") };
            pecas::dentro(ui, onde, |ui| vazio(ui, Icone::PastaAberta, n, x, |_| {}));
        }
        let foco = ui.memory(|m| m.has_focus(id));
        let mut abrir = None;
        let mut fazer: Option<Box<dyn FnOnce(&mut Self)>> = None;
        let mut marcar = None;
        let alvo = std::mem::take(&mut t.ir).then(|| t.cursor.unwrap_or(0));
        let fundo = ui.interact(onde, id.with("fundo"), Sense::click());
        if fundo.clicked() {
            t.escolhidas.clear();
        }
        {
            let t = &*t;
            let mut u = ui.new_child(UiBuilder::new().max_rect(onde).layout(Layout::top_down(Align::Min)));
            u.set_clip_rect(ui.clip_rect().intersect(onde));
            pecas::linhas(&mut u, id, 31., t.visiveis.len(), alvo, |ui, i, r| {
                let e = &t.entradas[t.visiveis[i]];
                let nome = mostrar(&e.nome);
                let resp = ui.interact(r, id.with(&e.nome), Sense::click());
                let esta = t.escolhidas.contains(&e.nome);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::ListItem, true, esta, nome.as_str()));
                let p = ui.painter();
                if esta {
                    p.rect_filled(r.shrink2(vec2(6., 0.5)), 8, if foco { c.escolhido } else { c.realce });
                } else if resp.hovered() {
                    p.rect_filled(r.shrink2(vec2(6., 0.5)), 8, com_alfa(c.realce, 0.7));
                }
                if foco && t.cursor == Some(i) {
                    p.rect_stroke(r.shrink2(vec2(6., 0.5)), 8, Stroke::new(1., com_alfa(c.destaque, 0.7)), egui::StrokeKind::Inside);
                }
                let [cn, ct, cq, cp] = colunas(r);
                icones::pintar(p, Rect::from_min_size(cn.min, vec2(18., cn.height())), icone_de(e), 16., if e.quebrado { c.aviso.texto } else if e.pasta() { c.destaque } else { c.apagado });
                let fim = escrever(p, cn.with_min_x(cn.left() + 26.), &nome, normal(13.5), if e.nome.starts_with('.') { c.suave } else { c.texto });
                if let Some(x) = &e.elo {
                    escrever(p, cn.with_min_x(fim + 10.), &format!("para {}", mostrar(x)), normal(12.), c.apagado);
                }
                if e.especie == Especie::Arquivo {
                    escrever_fim(p, ct, &tamanho(e.atributos.tamanho), normal(12.5), c.suave);
                }
                if e.atributos.quando > 0 && cq.width() > 10. {
                    escrever(p, cq, &faz(e.atributos.quando), normal(12.5), c.suave);
                }
                if cp.width() > 10. {
                    escrever(p, cp, &format!("{}  {}", e.permissoes(), e.dono), mono(11.5), c.apagado);
                }
                if resp.clicked() || resp.secondary_clicked() {
                    marcar = Some((i, ui.input(|x| x.modifiers), resp.secondary_clicked() && esta));
                    ui.memory_mut(|m| m.request_focus(id));
                }
                if resp.double_clicked() {
                    abrir = Some(i);
                }
                menu_de_contexto(&resp, |m| {
                    let marcadas = if esta { t.marcadas() } else { vec![e.clone()] };
                    let um = marcadas.len() == 1;
                    if um && m.item(if e.pasta() { Icone::PastaAberta } else { Icone::Olho }, if e.pasta() { "Abrir" } else { "Ver e editar" }) {
                        abrir = Some(i);
                    }
                    if m.item(Icone::Baixar, "Baixar") {
                        let v = marcadas.clone();
                        fazer = Some(Box::new(move |a| a.baixar(chave, v, pasta_de_downloads())));
                    }
                    if m.item(None, "Baixar para outra pasta") {
                        let v = marcadas.clone();
                        fazer = Some(Box::new(move |a| {
                            a.tarefas.fazer(
                                || sistema::escolher::pasta("Baixar para", None),
                                move |a, p| {
                                    if let Some(p) = p {
                                        a.baixar(chave, v, p);
                                    }
                                },
                            );
                        }));
                    }
                    m.separar();
                    if um {
                        if m.com(Item::novo(Icone::Editar, "Renomear").atalho("F2")) {
                            let e = e.clone();
                            fazer = Some(Box::new(move |a| a.renomear_remoto(chave, &e)));
                        }
                        if e.elo.is_none() && m.item(Icone::Cadeado, "Permissões") {
                            let e = e.clone();
                            fazer = Some(Box::new(move |a| a.permissoes(chave, &e)));
                        }
                        if m.item(Icone::Copiar, "Copiar o caminho") {
                            self.copiar(&e.caminho, "Caminho copiado.");
                        }
                        m.separar();
                    }
                    if m.com(Item::novo(Icone::Lixeira, "Apagar").perigo().atalho("Del")) {
                        fazer = Some(Box::new(move |a| a.apagar_do_servidor(chave, marcadas)));
                    }
                });
                if e.atributos.quando > 0 {
                    pecas::dica(resp, &format!("{nome}\n{}{}", data_e_hora(e.atributos.quando), if e.quebrado { "\nO atalho aponta para algo que não existe" } else { "" }), None);
                }
            });
        }
        if let Some((i, m, manter)) = marcar {
            let nome = t.entradas[t.visiveis[i]].nome.clone();
            if m.shift && let Some(a) = t.ancora {
                t.escolhidas = (a.min(i)..=a.max(i)).map(|k| t.entradas[t.visiveis[k]].nome.clone()).collect();
            } else if m.command {
                if !t.escolhidas.remove(&nome) {
                    t.escolhidas.insert(nome);
                }
                t.ancora = Some(i);
            } else if !manter {
                t.escolhidas = [nome].into();
                t.ancora = Some(i);
            }
            t.cursor = Some(i);
        }
        self.teclas_de_arquivos(ui, id, chave, t, &mut abrir);
        if let Some(i) = abrir {
            let e = t.entradas[t.visiveis[i]].clone();
            if e.pasta() {
                self.logo(move |a| a.ir_para_pasta(chave, &e.caminho, true));
            } else if e.especie == Especie::Arquivo && !e.quebrado {
                self.logo(move |a| a.abrir_remoto(chave, &e));
            }
        }
        if let Some(f) = fazer {
            self.depois.push(f);
        }
        // Alguém está arrastando arquivos por cima.
        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            ui.painter().rect(onde.shrink(6.), 12, com_alfa(c.destaque, 0.10), Stroke::new(2., c.destaque), egui::StrokeKind::Inside);
            ui.painter().text(onde.center(), egui::Align2::CENTER_CENTER, format!("Solte para enviar para {}", mostrar(nome_de(&t.pasta))), media(15.), c.texto);
        }
    }

    fn renomear_remoto(&mut self, chave: u64, e: &Entrada) {
        let de = e.caminho.clone();
        self.mostrar(Pedir::novo("Renomear", "Nome", "Renomear").icone(Icone::Editar).valor(mostrar(&e.nome)).conferir(nome_ruim).pronto(move |a: &mut Self, n, _| {
            let para = juntar(pai(&de), n.trim());
            a.no_servidor(chave, move |c| c.renomear(&de, &para));
        }));
    }

    fn teclas_de_arquivos(&mut self, ui: &Ui, id: Id, chave: u64, t: &mut Tela, abrir: &mut Option<usize>) {
        ui.interact(Rect::NOTHING, id, Sense::focusable_noninteractive());
        if !ui.memory(|m| m.has_focus(id)) {
            return;
        }
        ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: false, horizontal_arrows: false, vertical_arrows: true, escape: false }));
        let k = |k| ui.input(|x| x.key_pressed(k));
        let n = t.visiveis.len();
        let shift = ui.input(|i| i.modifiers.shift);
        let novo = match t.cursor {
            Some(i) if k(Key::ArrowDown) => Some((i + 1).min(n.saturating_sub(1))),
            Some(i) if k(Key::ArrowUp) => Some(i.saturating_sub(1)),
            None if n > 0 && (k(Key::ArrowDown) || k(Key::ArrowUp)) => Some(0),
            _ if n > 0 && k(Key::Home) => Some(0),
            _ if n > 0 && k(Key::End) => Some(n - 1),
            _ => None,
        };
        if let Some(i) = novo {
            let nome = |i: usize| t.entradas[t.visiveis[i]].nome.clone();
            t.escolhidas = match t.ancora.filter(|_| shift) {
                Some(a) => (a.min(i)..=a.max(i)).map(nome).collect(),
                None => [nome(i)].into(),
            };
            if !shift {
                t.ancora = Some(i);
            }
            t.cursor = Some(i);
            t.ir = true;
            ui.ctx().request_repaint();
        }
        if ui.input(|i| i.modifiers.command && i.key_pressed(Key::A)) {
            t.escolhidas = t.visiveis.iter().map(|i| t.entradas[*i].nome.clone()).collect();
        }
        if k(Key::Enter) {
            *abrir = t.cursor;
        }
        if k(Key::Backspace) && t.pasta != "/" {
            let p = pai(&t.pasta).to_owned();
            self.logo(move |a| a.ir_para_pasta(chave, &p, true));
        }
        let marcadas = t.marcadas();
        if k(Key::Delete) && !marcadas.is_empty() {
            self.apagar_do_servidor(chave, marcadas);
        } else if k(Key::F2) && marcadas.len() == 1 {
            self.renomear_remoto(chave, &marcadas[0]);
        }
    }

    fn pe_de_arquivos(&mut self, ui: &mut Ui, r: Rect, t: &Tela) {
        let c = cores();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1., c.linha));
        let q = r.shrink2(vec2(14., 0.));
        let marcadas = t.marcadas();
        let texto = if marcadas.is_empty() { plural(t.visiveis.len(), "item", "itens") } else { format!("{} de {} escolhidos, {}", marcadas.len(), t.visiveis.len(), tamanho(marcadas.iter().filter(|e| !e.pasta()).map(|e| e.atributos.tamanho).sum())) };
        escrever(ui.painter(), q, &texto, normal(12.), c.suave);
        let mut fim = String::new();
        if let Some((livre, total)) = t.espaco.filter(|e| e.1 > 0) {
            fim = format!("{} livres de {}", tamanho(livre), tamanho(total));
        }
        let x = escrever_fim(ui.painter(), q, &fim, normal(12.), c.apagado);
        let resp = ui.interact(q.with_min_x(x.min(q.right() - 20.)), Id::unique("ficha do servidor"), Sense::hover());
        pecas::dica(resp, &format!("{}\nEntrou por {}\n{}", t.ficha.programa, t.ficha.como, t.ficha.digital), None);
    }

    fn ver_transferencias(&mut self, ui: &mut Ui, r: Rect) {
        let c = cores();
        ui.painter().rect_filled(r, 0, com_alfa(c.realce, 0.5));
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1., c.linha));
        ui.ctx().request_repaint_after(Duration::from_millis(150));
        for (i, t) in self.transferencias.lista.iter().take(4).enumerate() {
            let l = Rect::from_min_size(r.min + vec2(14., 4. + i as f32 * 42.), vec2(r.width() - 28., 42.));
            let a = t.andou.lock().unwrap();
            let passou = t.inicio.elapsed().as_secs_f64();
            let por_segundo = if passou > 0.5 { a.feito as f64 / passou } else { 0. };
            icones::pintar(ui.painter(), Rect::from_min_size(l.min, vec2(18., 26.)), if t.sobe { Icone::Enviar } else { Icone::Baixar }, 15., c.destaque);
            let mut texto = if a.total == 0 { "preparando".into() } else { format!("{} de {}", tamanho(a.feito), tamanho(a.total)) };
            if por_segundo > 0. && a.total > a.feito {
                texto.push_str(&format!(", {} por segundo, {}", tamanho(por_segundo as u64), falta((a.total - a.feito) as f64 / por_segundo)));
            }
            let linha = Rect::from_min_max(pos2(l.left() + 26., l.top()), pos2(l.right() - 36., l.top() + 26.));
            let x = escrever_fim(ui.painter(), linha, &texto, normal(12.), c.suave);
            let nome = if a.arquivos.1 > 1 { format!("{}, {} de {}: {}", t.nome, a.arquivos.0 + 1, a.arquivos.1, mostrar(&a.agora)) } else { t.nome.clone() };
            escrever(ui.painter(), linha.with_max_x(x - 12.), &nome, media(12.5), c.texto);
            let trilho = Rect::from_min_size(pos2(linha.left(), l.top() + 28.), vec2(linha.width(), 5.));
            ui.painter().rect_filled(trilho, 3, com_alfa(c.linha_forte, 0.6));
            let parte = if a.total > 0 { a.feito as f32 / a.total as f32 } else { 0. };
            ui.painter().rect_filled(trilho.with_max_x(trilho.left() + trilho.width() * parte.min(1.)), 3, c.destaque);
            pecas::dentro(ui, Rect::from_min_size(pos2(l.right() - 28., l.top() + 6.), vec2(28., 28.)), |ui| {
                if Botao::so_icone(Icone::Fechar, format!("Cancelar {}", t.nome)).leve().altura(28.).ver(ui).clicked() {
                    t.parar.agora();
                }
            });
        }
    }
}

fn falta(s: f64) -> String {
    if s < 60. { format!("faltam {} s", s.ceil() as u64) } else if s < 5400. { format!("faltam {} min", (s / 60.).round() as u64) } else { format!("faltam {:.0} h", s / 3600.) }
}

fn pasta_de_downloads() -> PathBuf {
    sistema::downloads()
}

fn nome_ruim(t: &str) -> Option<String> {
    let t = t.trim();
    (t.contains('/') || t == "." || t == "..").then(|| "Este nome não pode ter barra.".into())
}

/// Nome, tamanho, data e permissões. As últimas somem quando falta espaço.
fn colunas(r: Rect) -> [Rect; 4] {
    let r = r.shrink2(vec2(16., 0.));
    let l = r.width();
    let permissoes = if l > 760. { 210. } else { 0. };
    let quando = if l > 430. { 130. } else { 0. };
    let q = |de: f32, ate: f32| Rect::from_min_max(pos2(de, r.top()), pos2(ate, r.bottom()));
    let p = r.right() - permissoes;
    let d = p - quando;
    let t = d - 90.;
    [q(r.left(), t - 10.), q(t, d - 18.), q(d, p - 8.), q(p, r.right())]
}

/// Leva a fila inteira, contando o que já foi.
fn correr<T>(antes: anyhow::Result<()>, fila: &[T], andou: &Mutex<Andou>, mut um: impl FnMut(&T, &mut dyn FnMut(u64)) -> anyhow::Result<()>, peso: impl Fn(&T) -> u64, nome: impl Fn(&T) -> String) -> (usize, anyhow::Result<()>) {
    if antes.is_err() {
        return (0, antes);
    }
    {
        let mut a = andou.lock().unwrap();
        a.total = fila.iter().map(&peso).sum();
        a.arquivos = (0, fila.len());
    }
    let mut base = 0;
    for (i, f) in fila.iter().enumerate() {
        andou.lock().unwrap().agora = nome(f);
        if let Err(e) = um(f, &mut |n| andou.lock().unwrap().feito = base + n) {
            return (i, Err(e));
        }
        base += peso(f);
        let mut a = andou.lock().unwrap();
        a.feito = base;
        a.arquivos.0 = i + 1;
    }
    (fila.len(), Ok(()))
}

fn fechar((arquivos, r): (usize, anyhow::Result<()>), onde: Option<PathBuf>) -> Fim {
    match r {
        Ok(()) => Fim::Certo { arquivos, onde },
        Err(e) if parado(&e) => Fim::Parado,
        Err(e) => Fim::Erro { motivo: format!("{e:#}"), arquivos },
    }
}

/// Um arquivo do servidor aberto para editar.
struct Remoto {
    chave: u64,
    nome: String,
    caminho: String,
    original: String,
    texto: String,
    /// Quando mudou e o tamanho, na hora em que abri.
    antes: (i64, u64),
    crlf: bool,
    cortado: bool,
    gravando: Arc<Mutex<Gravando>>,
}

#[derive(Default)]
enum Gravando {
    #[default]
    Nada,
    Indo,
    Foi((i64, u64)),
    MudouLa,
    Falhou(String),
}

impl Remoto {
    fn gravar(&self, app: &mut Conduit, por_cima: bool) {
        let Some(c) = app.arquivos_de(self.chave).and_then(|t| t.conexao()) else {
            *self.gravando.lock().unwrap() = Gravando::Falhou("A conexão com o servidor caiu. O que você escreveu continua aqui.".into());
            return;
        };
        *self.gravando.lock().unwrap() = Gravando::Indo;
        let (caminho, antes, g) = (self.caminho.clone(), self.antes, self.gravando.clone());
        let texto = if self.crlf { self.texto.replace('\n', "\r\n") } else { self.texto.clone() };
        app.tarefas.fazer(
            move || {
                let r = (|| -> anyhow::Result<Gravando> {
                    if !por_cima {
                        let a = c.ver(&caminho)?;
                        if (a.quando, a.tamanho) != antes {
                            return Ok(Gravando::MudouLa);
                        }
                    }
                    c.gravar(&caminho, texto.as_bytes())?;
                    let a = c.ver(&caminho)?;
                    Ok(Gravando::Foi((a.quando, a.tamanho)))
                })();
                *g.lock().unwrap() = r.unwrap_or_else(|e| Gravando::Falhou(format!("{e:#}")));
            },
            |_, ()| {},
        );
    }
}

impl Dialogo<Conduit> for Remoto {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let tela = ctx.content_rect().size();
        let foi = {
            let mut g = self.gravando.lock().unwrap();
            if let Gravando::Foi(a) = &*g {
                let a = *a;
                *g = Gravando::Nada;
                Some(a)
            } else {
                None
            }
        };
        if let Some(a) = foi {
            self.antes = a;
            self.original = self.texto.clone();
            app.dizer(TomDoRecado::Certo, format!("{} gravado no servidor.", self.nome));
            app.reler_pasta(self.chave);
        }
        let mudou = self.texto != self.original;
        let (mut gravar, mut por_cima) = (false, false);
        let alto = (tela.y - 90.).clamp(260., 760.);
        let (fechar, saiu) = Janela::nova(("remoto", &self.caminho), self.nome.as_str()).icone(Icone::ArquivoTexto, c.marca).largura((tela.x - 80.).clamp(420., 980.)).altura(alto).firme().ver(ctx, |ui| {
            pecas::paragrafo_copiavel(ui, self.caminho.clone(), mono(12.), c.apagado);
            let g = self.gravando.lock().unwrap();
            match &*g {
                Gravando::MudouLa => pecas::faixa(ui, c.aviso, Icone::Alerta, "Este arquivo mudou no servidor depois que você abriu.", |ui| por_cima = Botao::novo("Gravar por cima").pequeno().perigo().ver(ui).clicked()),
                Gravando::Falhou(m) => pecas::faixa(ui, c.ruim, Icone::Alerta, m, |_| {}),
                _ if self.cortado => pecas::faixa(ui, c.aviso, Icone::Info, "O arquivo é grande, e aqui está só o começo. Para editar, baixe.", |_| {}),
                _ => {}
            }
            let indo = matches!(*g, Gravando::Indo);
            drop(g);
            let r = ui.available_rect_before_wrap();
            let r = r.with_max_y((r.top() + alto - 170.).max(r.top() + 120.));
            ui.allocate_rect(r, Sense::hover());
            ui.painter().rect(r, 10, c.fundo, Stroke::new(1., c.linha), egui::StrokeKind::Inside);
            let f = Folha { lingua: Linguagem::do_arquivo(&self.nome), quebrar: false, nome: "Conteúdo do arquivo", ..Default::default() };
            let id = Id::unique(("remoto", &self.caminho));
            if self.cortado {
                f.ler(ui, id, r.shrink(1.), &self.texto);
            } else {
                f.ver(ui, id, r.shrink(1.), &mut self.texto);
            }
            rodape(ui, |ui| {
                if !self.cortado {
                    gravar = Botao::novo("Gravar no servidor").principal().ocupado(indo).atalho("Ctrl+S").desligado_se((!mudou).then_some("Nada mudou")).ver(ui).clicked() || (mudou && !indo && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S)));
                }
                Botao::novo(if mudou { "Descartar" } else { "Fechar" }).leve().ver(ui).clicked()
            })
        });
        if gravar || por_cima {
            self.gravar(app, por_cima);
        }
        // Com algo por gravar, o Esc não joga fora.
        !(saiu || (fechar && !mudou))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn ordem_e_nomes() {
        let mut v = ["b10", "b9", "B1", "a", "á2"];
        v.sort_by_key(|t| natural(t));
        assert_eq!(v, ["a", "á2", "B1", "b9", "b10"]);
        assert!(nome_ruim("a/b").is_some() && nome_ruim("..").is_some() && nome_ruim(" a.b ").is_none());

    }
}
