//! A janela do Conduit: o estado, a moldura das telas e o que todas dividem.
pub mod abas;
pub mod acesso;
pub mod acoes;
pub mod ajustes;
pub mod ambiente;
pub mod arquivos;
pub mod arvore;
pub mod chegou;
pub mod codigo;
pub mod comparar;
pub mod editor;
pub mod envios;
pub mod escrita;
pub mod grupo;
pub mod historico;
pub mod janelas;
pub mod json;
pub mod lateral;
pub mod registro;
pub mod resposta;
pub mod rodar;
pub mod servidores;
pub mod tabela;

use crate::nucleo::{
    cofre::Cofre,
    cookies::Cookies,
    disco::Disco,
    historico::Historico,
    modelo::{Arvore, No, Request},
    rede::Proxy,
    variaveis,
    workspaces::{self, Rascunhos, Registro, Workspace},
};
use abas::{Aba, Conteudo};
use base::{
    dados,
    icones::Icone,
    janela::Programa,
    moldura::{C, CA, CS, ComMoldura, Comandos, Moldura, N, Pergunta},
    pecas::{Botao, Corte, Entrada, TomDoRecado, divisoria, pintar_ilha, vazio},
    sistema,
    tarefas::{Tarefas, Vez},
    tema::{Escolha, Marca},
};
use egui::{Context, Key, Modifiers, Rect, Ui, pos2};
use escrita::Sabe;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

pub const MARCA: Marca = Marca { matiz: 50., croma: 0.115, luz: (0.76, 0.53), neutro: (50., 0.006) };

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, Serialize, Deserialize)]
pub enum Vista {
    #[default]
    Requests,
    Historico,
    Servidores,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Ajustes {
    pub tema: Escolha,
    pub zoom: i32,
    pub lateral: f32,
    pub lateral_aberta: bool,
    /// A resposta embaixo do pedido, em vez de ao lado.
    pub em_pe: bool,
    /// Quanto da área fica com o pedido, ao lado e em pé.
    pub divisao: (f32, f32),
    pub quebrar: bool,
    /// Vazio usa o do sistema, `-` não usa nenhum.
    pub proxy: String,
    pub avisar: bool,
    pub salvar_sozinho: bool,
    pub enviar_sem_valor: bool,
    pub linguagem: String,
    pub registro: f32,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self { tema: Escolha::default(), zoom: 0, lateral: 280., lateral_aberta: true, em_pe: false, divisao: (0.5, 0.45), quebrar: true, proxy: String::new(), avisar: true, salvar_sozinho: false, enviar_sem_valor: false, linguagem: "cURL".into(), registro: 200. }
    }
}

impl Ajustes {
    pub fn proxy(&self) -> Proxy {
        match self.proxy.trim() {
            "" => Proxy::Sistema,
            "-" => Proxy::Nenhum,
            p => Proxy::Fixo(p.into()),
        }
    }
}

/// O workspace que está na tela.
pub struct Aberto {
    pub w: Workspace,
    pub disco: Arc<Mutex<Disco>>,
    pub arvore: Arc<Arvore>,
    /// Sobe a cada mudança na árvore ou nas variáveis da execução.
    pub versao: u64,
    pub historico: Historico,
    pub cookies: Cookies,
    pub execucao: Vec<(String, String)>,
    /// De requests que não estão em nenhuma aba.
    pub rascunhos: Rascunhos,
    pub ilegiveis: Vec<(String, String)>,
    pub cofre_fechado: Option<String>,
    sabe: HashMap<String, (u64, Sabe)>,
    gravar_em: Option<Instant>,
    gravando: bool,
    olhar_em: Instant,
    olhando: bool,
}

impl Aberto {
    pub fn cofre(&self, conta: &Path) -> Cofre {
        Cofre::novo(&self.w.pasta, conta)
    }
}

pub struct Conduit {
    pub ctx: Context,
    pub ajustes: Ajustes,
    pub tarefas: Tarefas<Self>,
    pub raiz: PathBuf,
    pub conta: PathBuf,
    /// Falso nos testes, para os ajustes da pessoa não serem tocados.
    pub guardar: bool,
    pub registro: Option<Registro>,
    pub ws: Option<Aberto>,
    /// Por que nenhum workspace abriu.
    pub sem_ws: String,
    pub abas: Vec<Aba>,
    /// A chave da aba à vista. Zero quando não há nenhuma.
    pub atual: u64,
    pub fechadas: Vec<String>,
    pub vista: Vista,
    pub lateral: lateral::Lateral,
    pub historico: historico::Lista,
    pub console: registro::Painel,
    pub transferencias: arquivos::Transferencias,
    pub moldura: Moldura<Self>,
    /// A paleta só com requests, do Ctrl+P.
    so_requests: bool,
    proxima: u64,
    vez_do_ws: Vez,
    gravar_em: Option<Instant>,
    guardar_telas_em: Option<Instant>,
    vistos: Ajustes,
    /// O que espera o fim do desenho.
    pub depois: Vec<Box<dyn FnOnce(&mut Self)>>,
    fechar: bool,
}

/// O que dá para pedir de qualquer lugar: por tecla, pela paleta ou por menu.
#[derive(Clone, PartialEq, Debug)]
pub enum Pedido {
    Paleta,
    IrPara,
    Enviar,
    Parar,
    Salvar,
    SalvarTudo,
    Url,
    Codigo,
    CopiarCurl,
    Localizar,
    Proximo,
    Variaveis,
    Vista(Vista),
    Importar,
    ColarCurl,
    Exportar,
    NovoRequest,
    NovaCollection,
    NovaPasta,
    NovoAmbiente,
    NovoServidor,
    Duplicar,
    Renomear,
    Excluir,
    Favorito,
    Rodar,
    FecharAba,
    FecharOutras,
    Reabrir,
    AbaAoLado(i32),
    AbaN(usize),
    Lateral,
    Console,
    EmPe,
    Cookies,
    Certificados,
    Globais,
    Workspaces,
    NovoWorkspace,
    PastaDoWorkspace,
    Ajustes,
    Teclas,
    Sobre,
    Zoom(i32),
    TelaCheia,
    Sair,
    Abrir(String),
    Ambiente(Option<String>),
    EditarAmbiente(String),
    Workspace(String),
    Servidor(String),
}

static COMANDOS: LazyLock<Comandos<Pedido>> = LazyLock::new(|| {
    use Pedido::*;
    const S: Modifiers = Modifiers::SHIFT;
    let ct = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: false };
    let mut v = vec![
        (Some((C, Key::K)), Paleta, Icone::Busca, "Procurar tudo"),
        (Some((C, Key::P)), IrPara, Icone::FlechaDireita, "Ir para um request"),
        (Some((C, Key::Enter)), Enviar, Icone::Enviar, "Enviar"),
        (Some((C, Key::Period)), Parar, Icone::Parar, "Cancelar o envio"),
        (Some((C, Key::S)), Salvar, Icone::Certo, "Salvar"),
        (Some((CS, Key::S)), SalvarTudo, Icone::Certo, "Salvar todas as abas"),
        (Some((C, Key::L)), Url, Icone::Elo, "Editar o endereço"),
        (Some((C, Key::G)), Codigo, Icone::ArquivoCodigo, "Gerar código"),
        (Some((CS, Key::C)), CopiarCurl, Icone::Copiar, "Copiar como cURL"),
        (Some((C, Key::F)), Localizar, Icone::Busca, "Procurar na resposta"),
        (Some((N, Key::F3)), Proximo, Icone::Busca, "Próximo achado"),
        (Some((C, Key::E)), Variaveis, Icone::Olho, "Ver as variáveis"),
        (Some((C, Key::H)), Vista(self::Vista::Historico), Icone::Historico, "Histórico"),
        (Some((CS, Key::H)), Vista(self::Vista::Requests), Icone::Lista, "Requests"),
        (Some((CS, Key::T)), Vista(self::Vista::Servidores), Icone::Disco, "Servidores"),
        (Some((C, Key::I)), Importar, Icone::Baixar, "Importar"),
        (Some((CS, Key::V)), ColarCurl, Icone::Colar, "Colar um cURL"),
        (Some((CS, Key::E)), Exportar, Icone::Enviar, "Exportar"),
        (Some((C, Key::N)), NovoRequest, Icone::Mais, "Novo request"),
        (Some((CS, Key::N)), NovaCollection, Icone::Cubo, "Nova collection"),
        (Some((CA, Key::N)), NovaPasta, Icone::PastaMais, "Nova pasta"),
        (Some((CA, Key::E)), NovoAmbiente, Icone::Globo, "Novo ambiente"),
        (None, NovoServidor, Icone::Disco, "Novo servidor"),
        (Some((C, Key::D)), Duplicar, Icone::Copiar, "Duplicar"),
        (Some((N, Key::F2)), Renomear, Icone::Editar, "Renomear"),
        (None, Excluir, Icone::Lixeira, "Excluir"),
        (Some((CS, Key::F)), Favorito, Icone::Estrela, "Marcar ou desmarcar favorito"),
        (Some((CS, Key::R)), Rodar, Icone::Tocar, "Rodar a pasta inteira"),
        (Some((C, Key::W)), FecharAba, Icone::Fechar, "Fechar a aba"),
        (None, FecharOutras, Icone::Fechar, "Fechar as outras abas"),
        (Some((CA, Key::T)), Reabrir, Icone::Desfazer, "Reabrir a aba fechada"),
        (Some((ct, Key::Tab)), AbaAoLado(1), Icone::SetaDireita, "Próxima aba"),
        (Some((Modifiers { shift: true, ..ct }, Key::Tab)), AbaAoLado(-1), Icone::SetaEsquerda, "Aba anterior"),
        (Some((C, Key::B)), Lateral, Icone::PainelLado, "Mostrar ou esconder a lateral"),
        (Some((C, Key::Backtick)), Console, Icone::PainelBaixo, "Registro desta sessão"),
        (Some((CA, Key::V)), EmPe, Icone::Colunas, "Resposta ao lado ou embaixo"),
        (Some((C, Key::J)), Cookies, Icone::Cereja, "Cookies"),
        (None, Certificados, Icone::Cadeado, "Certificados"),
        (None, Globais, Icone::Globo, "Variáveis globais"),
        (None, Workspaces, Icone::Gaveta, "Workspaces"),
        (None, NovoWorkspace, Icone::Gaveta, "Novo workspace"),
        (None, PastaDoWorkspace, Icone::Pasta, "Abrir a pasta do workspace"),
        (Some((C, Key::Comma)), Ajustes, Icone::Ajustes, "Ajustes"),
        (Some((N, Key::F1)), Teclas, Icone::Teclado, "Atalhos do teclado"),
        (None, Sobre, Icone::Info, "Sobre o Conduit"),
        (Some((C, Key::Equals)), Zoom(1), Icone::Mais, "Aumentar o zoom"),
        (Some((C, Key::Plus)), Zoom(1), Icone::Mais, "Aumentar o zoom"),
        (Some((C, Key::Minus)), Zoom(-1), Icone::Menos, "Diminuir o zoom"),
        (Some((C, Key::Num0)), Zoom(0), Icone::Busca, "Zoom normal"),
        (Some((N, Key::F11)), TelaCheia, Icone::TelaCheia, "Tela cheia"),
        (Some((C, Key::Q)), Sair, Icone::Fechar, "Sair"),
    ];
    let _ = S;
    for (i, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9].into_iter().enumerate() {
        v.push((Some((C, k)), AbaN(i), Icone::Janela, "Ir para a aba deste número"));
    }
    Comandos::novos(v)
});

pub fn tecla_de(p: &Pedido) -> &'static str {
    COMANDOS.tecla(p)
}

static VAZIA: LazyLock<Arvore> = LazyLock::new(Arvore::default);

pub fn arquivo_de_ajustes(conta: &Path) -> PathBuf {
    conta.join("config.json")
}

impl Conduit {
    pub fn novo(ctx: &Context) -> Self {
        let conta = workspaces::conta();
        let mut a = Self::com(ctx, &workspaces::raiz(), &conta, dados::ler(&arquivo_de_ajustes(&conta)));
        a.guardar = true;
        std::thread::spawn(crate::nucleo::rede::aquecer);
        a
    }

    pub fn com(ctx: &Context, raiz: &Path, conta: &Path, ajustes: Ajustes) -> Self {
        let mut a = Self {
            ctx: ctx.clone(),
            tarefas: Tarefas::novas(ctx),
            raiz: raiz.into(),
            conta: conta.into(),
            guardar: false,
            registro: None,
            ws: None,
            sem_ws: String::new(),
            abas: vec![],
            atual: 0,
            fechadas: vec![],
            vista: Vista::default(),
            lateral: Default::default(),
            historico: Default::default(),
            console: Default::default(),
            transferencias: Default::default(),
            moldura: Moldura::default(),
            so_requests: false,
            proxima: 0,
            vez_do_ws: Vez::default(),
            gravar_em: None,
            guardar_telas_em: None,
            vistos: ajustes.clone(),
            ajustes,
            depois: vec![],
            fechar: false,
        };
        a.comecar();
        a
    }

    /// Abre o último workspace. Na primeira vez, cria o de exemplos.
    fn comecar(&mut self) {
        let r = match Registro::ler(&self.raiz) {
            Ok(r) => r,
            Err(e) => {
                self.sem_ws = format!("{e:#}");
                return;
            }
        };
        let vazio = r.lista().is_empty();
        self.registro = Some(r);
        if vazio {
            let dispensou = dados::ler::<serde_json::Value>(&self.raiz.join("preferencias.json"))["exemplosDispensados"] == true;
            if dispensou { self.criar_workspace("Meu workspace", false) } else { self.criar_workspace("Exemplos", true) }
        } else if let Some(w) = self.registro.as_ref().and_then(Registro::ativo) {
            self.abrir_workspace(&w.id);
        } else {
            self.sem_ws = "As pastas dos workspaces da lista não existem mais.".into();
        }
    }

    // ---- workspace ----

    pub fn criar_workspace(&mut self, nome: &str, exemplos: bool) {
        let Some(r) = &mut self.registro else { return };
        match r.criar(nome, None) {
            Ok(workspaces::Criado::Voltou(w)) => {
                self.abrir_workspace(&w.id);
                if !exemplos {
                    self.dizer(TomDoRecado::Info, format!("Havia uma pasta guardada com este nome, e {} voltou com tudo.", w.nome));
                }
            }
            Ok(workspaces::Criado::Novo(w)) => {
                self.abrir_workspace(&w.id);
                self.mudar(|a| *a = if exemplos { workspaces::exemplos() } else { Arvore { collections: vec![], ..Default::default() } });
                if exemplos && let Some(id) = self.arvore().collections.first().and_then(|c| c.itens().first()).map(|n| n.id.clone()) {
                    self.abrir_request(&id);
                }
            }
            Err(e) => self.dizer_erro("Não consegui criar o workspace", &format!("{e:#}")),
        }
    }

    pub fn abrir_workspace(&mut self, id: &str) {
        if self.ws.as_ref().is_some_and(|w| w.w.id == id) {
            return;
        }
        self.largar_workspace();
        let Some(w) = self.registro.as_ref().and_then(|r| r.achar(id)) else { return };
        match workspaces::abrir(&self.raiz, &w, &self.conta) {
            Ok((disco, arvore, avisos, copia)) => {
                if let Some(r) = &mut self.registro
                    && let Err(e) = r.abrir(id)
                {
                    let t = format!("{e:#}");
                    self.dizer_erro("", &t);
                }
                let pasta = w.pasta.clone();
                self.ws = Some(Aberto {
                    disco: Arc::new(Mutex::new(disco)),
                    arvore: Arc::new(arvore),
                    versao: 1,
                    historico: Historico::vazio(&pasta),
                    cookies: Cookies::ler(&pasta),
                    execucao: vec![],
                    rascunhos: workspaces::ler_rascunhos(&pasta),
                    ilegiveis: avisos.ilegiveis,
                    cofre_fechado: avisos.cofre,
                    sabe: HashMap::new(),
                    gravar_em: None,
                    gravando: false,
                    olhar_em: Instant::now() + Duration::from_secs(2),
                    olhando: false,
                    w,
                });
                self.sem_ws.clear();
                self.trazer_telas();
                self.ler_historico();
                if let Some(p) = copia {
                    self.dizer(TomDoRecado::Info, format!("Guardei uma cópia deste workspace em {} antes de mexer nele.", sistema::curto(&p)));
                }
            }
            Err(e) => self.sem_ws = format!("{e:#}"),
        }
    }

    /// Grava tudo e fecha o que é deste workspace.
    pub fn largar_workspace(&mut self) {
        self.gravar_ja();
        for a in &mut self.abas {
            a.parar();
        }
        self.vez_do_ws.cancelar();
        self.abas.clear();
        self.fechadas.clear();
        self.atual = 0;
        self.ws = None;
        self.lateral = Default::default();
        self.historico = Default::default();
        self.console.limpar();
    }

    pub fn arvore(&self) -> &Arvore {
        self.ws.as_ref().map_or(&VAZIA, |w| &w.arvore)
    }
    pub fn no(&self, id: &str) -> Option<&No> {
        self.arvore().no(id)
    }

    /// Toda mudança na árvore passa por aqui, e vai para o disco logo depois.
    pub fn mudar<T>(&mut self, f: impl FnOnce(&mut Arvore) -> T) -> Option<T> {
        let w = self.ws.as_mut()?;
        let r = f(Arc::make_mut(&mut w.arvore));
        w.versao += 1;
        w.gravar_em = Some(Instant::now() + Duration::from_millis(400));
        Some(r)
    }

    /// As variáveis que valem para um item. Vazio quer dizer fora de qualquer collection.
    pub fn sabe(&mut self, id: &str) -> Sabe {
        let Some(w) = &mut self.ws else { return Sabe::default() };
        if let Some((v, s)) = w.sabe.get(id)
            && *v == w.versao
        {
            return s.clone();
        }
        let mut linhagem = w.arvore.linhagem(id);
        // Para um grupo, as variáveis dele também contam.
        if let Some(n) = w.arvore.no(id).filter(|n| !n.e_request()) {
            linhagem.push(n);
        }
        let s = Sabe(Arc::new(variaveis::juntar(&w.arvore, &linhagem, &w.execucao)));
        w.sabe.retain(|_, (v, _)| *v == w.versao);
        w.sabe.insert(id.into(), (w.versao, s.clone()));
        s
    }

    pub fn por_na_execucao(&mut self, nome: &str, valor: &str) {
        if let Some(w) = &mut self.ws {
            w.execucao.retain(|(k, _)| k != nome);
            w.execucao.push((nome.into(), valor.into()));
            w.versao += 1;
        }
    }

    fn ler_historico(&mut self) {
        let Some(w) = &self.ws else { return };
        let pasta = w.w.pasta.clone();
        let senha = self.vez_do_ws.nova();
        self.tarefas.fazer(
            move || Historico::abrir(&pasta),
            move |a, h| {
                if let Some(w) = a.ws.as_mut().filter(|_| senha.vale()) {
                    // O que foi enviado enquanto lia já está no arquivo, mas pode não ter entrado.
                    let novos: Vec<_> = w.historico.lista.iter().filter(|r| !h.lista.iter().any(|x| x.id == r.id)).cloned().collect();
                    w.historico = h;
                    w.historico.lista.splice(0..0, novos);
                    a.lateral.mudou = true;
                }
            },
        );
    }

    // ---- disco ----

    fn cuidar_do_disco(&mut self) {
        let agora = Instant::now();
        let Some(w) = &mut self.ws else { return };
        if let Some(q) = w.gravar_em.filter(|_| !w.gravando) {
            if q > agora {
                self.ctx.request_repaint_after(q - agora);
            } else {
                w.gravar_em = None;
                w.gravando = true;
                let (disco, arvore, id) = (w.disco.clone(), w.arvore.clone(), w.w.id.clone());
                self.tarefas.fazer(move || disco.lock().unwrap_or_else(|e| e.into_inner()).gravar(&arvore).map_err(|e| format!("{e:#}")), move |a, r| a.gravou(&id, r));
                return;
            }
        }
        if w.gravar_em.is_none() && !w.gravando && !w.olhando && w.olhar_em <= agora && self.ctx.input(|i| i.focused) {
            w.olhando = true;
            let (disco, id) = (w.disco.clone(), w.w.id.clone());
            self.tarefas.fazer(
                move || disco.lock().unwrap_or_else(|e| e.into_inner()).mudou_por_fora(),
                move |a, mudou| {
                    let Some(w) = a.ws.as_mut().filter(|w| w.w.id == id) else { return };
                    w.olhando = false;
                    w.olhar_em = Instant::now() + Duration::from_secs(3);
                    a.ctx.request_repaint_after(Duration::from_secs(3));
                    if mudou {
                        a.reler();
                    }
                    a.rascunhos_de_fora();
                },
            );
        }
    }

    fn gravou(&mut self, id: &str, r: Result<crate::nucleo::disco::Resumo, String>) {
        let Some(w) = self.ws.as_mut().filter(|w| w.w.id == id) else { return };
        w.gravando = false;
        match r {
            Ok(r) => {
                if let Some(e) = r.cofre {
                    self.dizer_erro("O cofre não aceitou os segredos", &e);
                }
                if !r.conflitos.is_empty() {
                    let quantos = base::texto::plural(r.conflitos.len(), "arquivo mudou", "arquivos mudaram");
                    self.dizer_erro("", &format!("{quantos} também por fora, e ficou o que está aqui. O que havia foi para uma cópia.\n\n{}", r.conflitos.join("\n")));
                }
                if r.reler {
                    self.reler();
                }
            }
            Err(e) => {
                // Tenta de novo daqui a pouco: o disco pode ter voltado.
                w.gravar_em = Some(Instant::now() + Duration::from_secs(8));
                self.dizer_erro("Não consegui gravar o workspace", &e);
            }
        }
    }

    /// Lê de novo o que está no disco, sem perder o que se está editando.
    pub fn reler(&mut self) {
        let Some(w) = &self.ws else { return };
        if w.gravar_em.is_some() || w.gravando {
            return;
        }
        let (disco, id, versao) = (w.disco.clone(), w.w.id.clone(), w.versao);
        self.tarefas.fazer(
            move || disco.lock().unwrap_or_else(|e| e.into_inner()).ler(),
            move |a, (arvore, avisos)| {
                let Some(w) = a.ws.as_mut().filter(|w| w.w.id == id && w.versao == versao) else { return };
                w.ilegiveis = avisos.ilegiveis;
                w.cofre_fechado = avisos.cofre;
                if *w.arvore != arvore {
                    w.arvore = Arc::new(arvore);
                    w.versao += 1;
                    a.acompanhar_a_arvore();
                    a.dizer(TomDoRecado::Info, "O workspace mudou por fora e foi relido.");
                }
            },
        );
    }

    /// Alguém escreveu um rascunho por fora: ele entra como alteração por salvar.
    fn rascunhos_de_fora(&mut self) {
        let Some(w) = &self.ws else { return };
        let p = w.w.pasta.join(".conduit/rascunhos.json");
        let quando = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        if quando == self.lateral.rascunhos_vistos {
            return;
        }
        self.lateral.rascunhos_vistos = quando;
        let novos = workspaces::ler_rascunhos(&w.w.pasta);
        let mut chegaram = 0;
        for (id, r) in novos {
            let Some(salvo) = self.no(&id).and_then(No::como_request) else { continue };
            let atual: &Request = self.abas.iter().find_map(|a| a.editor().filter(|e| e.id == id).map(|e| &e.request)).or_else(|| self.ws.as_ref()?.rascunhos.get(&id)).unwrap_or(salvo);
            if atual.retrato() == r.retrato() {
                continue;
            }
            chegaram += 1;
            match self.abas.iter_mut().find_map(|a| a.editor_mut().filter(|e| e.id == id)) {
                Some(e) => e.trocar(r),
                None => drop(self.ws.as_mut().map(|w| w.rascunhos.insert(id, r))),
            }
        }
        if chegaram > 0 {
            self.lateral.mudou = true;
            self.dizer(TomDoRecado::Info, format!("{} por fora, ainda por salvar.", base::texto::plural(chegaram, "request mudou", "requests mudaram")));
        }
    }

    /// Grava agora, sem esperar a vez. É o que acontece ao fechar e ao trocar de workspace.
    pub fn gravar_ja(&mut self) {
        self.guardar_telas();
        let Some(w) = &mut self.ws else { return };
        if w.gravar_em.take().is_some() || w.gravando {
            w.gravando = false;
            let r = w.disco.lock().unwrap_or_else(|e| e.into_inner()).gravar(&w.arvore);
            if let Err(e) = r {
                self.dizer_erro("Não consegui gravar o workspace", &format!("{e:#}"));
            }
        }
    }

    pub fn guardar_logo(&mut self) {
        self.guardar_telas_em.get_or_insert(Instant::now() + Duration::from_millis(700));
    }

    // ---- ajustes ----

    fn cuidar_dos_ajustes(&mut self) {
        let agora = Instant::now();
        if self.vistos != self.ajustes {
            self.vistos = self.ajustes.clone();
            self.gravar_em = Some(agora + Duration::from_millis(600));
        }
        for (q, telas) in [(self.gravar_em, false), (self.guardar_telas_em, true)] {
            match q {
                Some(q) if q > agora => self.ctx.request_repaint_after(q - agora),
                Some(_) if telas => self.guardar_telas(),
                Some(_) => self.gravar_ajustes(),
                None => {}
            }
        }
    }

    fn gravar_ajustes(&mut self) {
        self.gravar_em = None;
        if self.guardar
            && let Err(e) = dados::gravar(&arquivo_de_ajustes(&self.conta), &self.ajustes)
        {
            self.dizer_erro("Não consegui gravar os ajustes", &format!("{e:#}"));
        }
    }

    pub fn nova_chave(&mut self) -> u64 {
        self.proxima += 1;
        self.proxima
    }

    pub fn perguntar_saida(&mut self) {
        let n = self.abas.iter().filter(|a| a.editor().is_some_and(|e| e.envio.is_some())).count() + self.transferencias.andando();
        self.mostrar(Pergunta::nova("Ainda há algo em andamento", format!("{} no meio. Fechar agora cancela.", base::texto::plural(n, "envio ou transferência está", "envios ou transferências estão")), "Fechar assim mesmo").perigo().sim(|a: &mut Self, _| {
            a.fechar = true;
            a.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }));
    }

    fn largar(&mut self, ctx: &Context) {
        let soltos: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if soltos.is_empty() {
            return;
        }
        // Numa aba de servidor os arquivos sobem. Em qualquer outro lugar, são importados.
        if self.soltar_no_servidor(&soltos) || self.soltar_no_editor(&soltos) {
            return;
        }
        for p in soltos {
            self.importar(&p);
        }
    }

    fn ver_sem_workspace(&mut self, ui: &mut Ui, onde: Rect) {
        pintar_ilha(ui.painter(), onde);
        let motivo = if self.sem_ws.is_empty() { "Crie um workspace para começar.".to_owned() } else { self.sem_ws.clone() };
        ui.scope_builder(egui::UiBuilder::new().max_rect(onde), |ui| {
            vazio(ui, Icone::Gaveta, "Nenhum workspace aberto", &motivo, |ui| {
                if Botao::novo("Workspaces").principal().ver(ui).clicked() {
                    self.pedir(Pedido::Workspaces);
                }
                if Botao::novo("Abrir a pasta").ver(ui).clicked() {
                    sistema::abrir_caminho(&self.raiz);
                }
            });
        });
    }
}

impl ComMoldura for Conduit {
    type Pedido = Pedido;
    fn moldura(&mut self) -> &mut Moldura<Self> {
        &mut self.moldura
    }
    fn comandos() -> &'static Comandos<Pedido> {
        &COMANDOS
    }
    fn pedir(&mut self, p: Pedido) {
        self.atender(p);
    }

    fn entradas(&self, _: &str) -> Vec<Entrada<Pedido>> {
        let mut v = Vec::new();
        let uso = self.ws.as_ref().map(|w| w.historico.uso()).unwrap_or_default();
        self.arvore().andar(&mut |n, pais| {
            if let Some(r) = n.como_request() {
                let caminho = pais.iter().map(|p| p.nome.as_str()).collect::<Vec<_>>().join(" / ");
                v.push((uso.get(&n.id).map_or(0, |u| u.1), Entrada { valor: Pedido::Abrir(n.id.clone()), icone: Icone::FlechaDireita, nome: format!("{} {}", r.metodo, n.nome), detalhe: caminho, atalho: String::new() }));
            }
        });
        // Os usados há pouco primeiro. Sem nada escrito, só alguns, para os comandos aparecerem.
        v.sort_by_key(|(q, _)| std::cmp::Reverse(*q));
        let requests = v.into_iter().map(|(_, e)| e);
        if self.so_requests {
            return requests.collect();
        }
        let requests: Vec<_> = requests.collect();
        let mut v: Vec<Entrada<Pedido>> = requests.iter().take(5).cloned().collect();
        let com_aba = self.abas.iter().any(|a| a.chave == self.atual);
        v.extend(COMANDOS.entradas(|p| {
            !matches!(p, Pedido::Paleta | Pedido::IrPara | Pedido::AbaN(_) | Pedido::AbaAoLado(_)) && (com_aba || !matches!(p, Pedido::Enviar | Pedido::Parar | Pedido::Salvar | Pedido::Url | Pedido::Codigo | Pedido::CopiarCurl | Pedido::Localizar | Pedido::Proximo | Pedido::FecharAba | Pedido::FecharOutras))
        }));
        let por = |valor, icone, nome: String, detalhe: &str| Entrada { valor, icone, nome, detalhe: detalhe.into(), atalho: String::new() };
        for e in &self.arvore().ambientes {
            v.push(por(Pedido::Ambiente(Some(e.id.clone())), Icone::Globo, format!("Usar o ambiente {}", e.nome), "ambiente"));
            v.push(por(Pedido::EditarAmbiente(e.id.clone()), Icone::Editar, format!("Editar o ambiente {}", e.nome), "ambiente"));
        }
        for s in &self.arvore().servidores {
            let p = crate::nucleo::sftp::Perfil::ler(s);
            v.push(por(Pedido::Servidor(p.id.clone()), Icone::Disco, format!("Abrir {}", p.nome), &p.rotulo()));
        }
        for w in self.registro.iter().flat_map(Registro::lista) {
            if self.ws.as_ref().is_none_or(|a| a.w.id != w.id) {
                v.push(por(Pedido::Workspace(w.id), Icone::Gaveta, format!("Ir para {}", w.nome), "workspace"));
            }
        }
        v.extend(requests.into_iter().skip(5));
        v
    }
}

impl Programa for Conduit {
    fn tema(&self) -> Escolha {
        self.ajustes.tema
    }
    fn zoom(&self) -> f32 {
        1. + self.ajustes.zoom as f32 / 10.
    }

    fn recado(&mut self, _: &Context, comando: &str) {
        if let Some(p) = comando.strip_prefix("abrir ") {
            self.importar(Path::new(p));
        } else if let Some(id) = comando.strip_prefix("request ") {
            self.abrir_request(id);
        }
    }

    fn antes(&mut self, ctx: &Context) {
        for v in self.tarefas.voltas() {
            v(self);
        }
        if !self.moldura.paleta.aberta {
            self.so_requests = false;
        }
        self.ver_teclas(ctx);
        self.largar(ctx);
        self.cuidar_do_disco();
        self.cuidar_dos_ajustes();
    }

    fn tela(&mut self, ui: &mut Ui) {
        let mut corte = Corte(ui.max_rect().shrink(8.));
        if self.ws.is_none() {
            self.ver_sem_workspace(ui, corte.0);
        } else {
            if self.ajustes.lateral_aberta {
                let lateral = corte.esquerda(self.ajustes.lateral, 8.);
                let vao = Rect::from_min_max(pos2(lateral.right(), lateral.top()), pos2(corte.0.left(), lateral.bottom()));
                divisoria(ui, "lateral", vao, &mut self.ajustes.lateral, 230.0..=520., 280., false);
                self.ver_lateral(ui, lateral);
            }
            if self.console.aberto {
                let r = corte.base(self.ajustes.registro, 8.);
                let vao = Rect::from_min_max(pos2(r.left(), corte.0.bottom()), pos2(r.right(), r.top()));
                divisoria(ui, "registro", vao, &mut self.ajustes.registro, 110.0..=520., 200., true);
                self.ver_registro(ui, r);
            }
            self.ver_abas(ui, corte.0);
        }
        for f in std::mem::take(&mut self.depois) {
            f(self);
        }
        let ctx = ui.ctx().clone();
        self.ver_moldura(&ctx);
    }

    fn pode_fechar(&mut self, _: &Context) -> bool {
        if self.fechar || self.transferencias.andando() == 0 && !self.abas.iter().any(|a| a.editor().is_some_and(|e| e.envio.is_some())) {
            return true;
        }
        self.perguntar_saida();
        false
    }

    fn fim(&mut self) {
        self.largar_workspace();
        self.gravar_ajustes();
    }
}

/// Os conteúdos de aba que guardam só o id.
pub fn e_do_no(c: &Conteudo, id: &str) -> bool {
    match c {
        Conteudo::Request(e) => e.id == id,
        Conteudo::Grupo(g) => g.id == id,
        Conteudo::Ambiente(a) => a.id == id,
        _ => false,
    }
}
