//! As janelas: workspaces, importar, exportar, colar um comando, cookies e certificados.
use super::{
    Conduit,
    abas::Conteudo,
    editor::quantos_requests,
    escrita::{Folha, por_cursor, rotulo},
    tabela::{arquivo_que_veio, pedir_arquivo},
};
use crate::nucleo::{
    curl,
    envio::senha_do_certificado,
    formatos::{self, Formato, Trazido},
    modelo::{Certificado, Modo, No},
    workspaces::{self, CORES, Workspace},
    x509,
};
use base::{
    codigo::Linguagem,
    cor::com_alfa,
    icones::Icone,
    moldura::{ComMoldura, Dialogo, Pedir, Pergunta},
    pecas::{self, Botao, Campo, Item, Janela, TomDoRecado, caixa, escrever, menu_do_botao, rodape},
    sistema,
    tema::{cores, forte, media, mono, normal},
    texto::plural,
};
use egui::{Align, Color32, Context, CursorIcon, Id, Layout, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use std::path::{Path, PathBuf};

pub fn cor_do_workspace(t: &str) -> Color32 {
    let n = u32::from_str_radix(t.trim_start_matches('#'), 16).unwrap_or(0x8e8e95);
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

/// Uma área rolável com altura certa dentro de uma janela.
fn rolagem(ui: &mut Ui, sal: &str, teto: f32, f: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().id_salt(sal).max_height(teto).min_scrolled_height(teto).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 2.;
        f(ui);
    });
}

fn teto(ctx: &Context, guardado: f32) -> f32 {
    (ctx.content_rect().height() - guardado).clamp(120., 460.)
}

// ---- workspaces ----

pub fn novo_workspace(app: &mut Conduit) {
    app.mostrar(Pedir::novo("Novo workspace", "Nome", "Criar").icone(Icone::Gaveta).texto("Cada workspace é uma pasta com arquivos de texto, com as collections, os ambientes e o histórico dele.").pronto(|a: &mut Conduit, t, _| {
        a.criar_workspace(t.trim(), false);
    }));
}

struct Workspaces;

pub fn abrir_workspaces(app: &mut Conduit) {
    app.mostrar(Workspaces);
}

impl Dialogo<Conduit> for Workspaces {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let lista = app.registro.as_ref().map(|r| r.lista()).unwrap_or_default();
        let aberto = app.ws.as_ref().map(|w| w.w.id.clone()).unwrap_or_default();
        let mut fazer: Option<Box<dyn FnOnce(&mut Conduit)>> = None;
        let mut fica = true;
        let alto = teto(ctx, 260.);
        let (fechar, saiu) = Janela::nova("workspaces", "Workspaces").icone(Icone::Gaveta, c.marca).largura(560.).ver(ctx, |ui| {
            rolagem(ui, "lista de workspaces", alto.min(lista.len() as f32 * 54. + 4.), |ui| {
                for (i, w) in lista.iter().enumerate() {
                    let existe = w.pasta.is_dir();
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, w.nome.as_str()));
                    if w.id == aberto || resp.hovered() {
                        ui.painter().rect_filled(r, 10, if w.id == aberto { c.escolhido } else { c.realce });
                    }
                    let q = Rect::from_center_size(pos2(r.left() + 26., r.center().y), vec2(30., 30.));
                    ui.painter().rect_filled(q, 10, cor_do_workspace(&w.cor));
                    let letra: String = w.nome.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                    ui.painter().text(q.center(), egui::Align2::CENTER_CENTER, letra, forte(15.), Color32::WHITE);
                    let x = Rect::from_min_max(pos2(r.left() + 54., r.top() + 7.), pos2(r.right() - 46., r.top() + 27.));
                    let fim = escrever(ui.painter(), x, &w.nome, media(14.), c.texto);
                    if w.id == aberto {
                        pecas::pintar_etiqueta(ui.painter(), pos2(fim + 10., x.center().y), None, "Aberto", c.bom, 80.);
                    }
                    escrever(ui.painter(), x.translate(vec2(0., 19.)), &if existe { sistema::curto(&w.pasta) } else { format!("A pasta não existe mais: {}", sistema::curto(&w.pasta)) }, mono(11.5), if existe { c.apagado } else { c.ruim.texto });
                    if resp.clicked() && existe {
                        let id = w.id.clone();
                        fazer = Some(Box::new(move |a| a.abrir_workspace(&id)));
                        fica = false;
                    }
                    pecas::dentro(ui, Rect::from_center_size(pos2(r.right() - 24., r.center().y), vec2(30., 30.)), |ui| {
                        let b = Botao::so_icone(Icone::OpcoesEmPe, format!("Ações de {}", w.nome)).leve().altura(30.).ver(ui);
                        menu_do_botao(&b, 240., |m| menu_do_workspace(m, w, i, &lista, &mut fazer));
                    });
                }
            });
            rodape(ui, |ui| {
                if Botao::novo("Novo workspace").icone(Icone::Mais).principal().ver(ui).clicked() {
                    fazer = Some(Box::new(novo_workspace));
                    fica = false;
                }
                if Botao::novo("Trazer uma pasta").icone(Icone::Pasta).dica("Abre um workspace que já existe em outro lugar, como um repositório clonado").ver(ui).clicked() {
                    fazer = Some(Box::new(|a| {
                        a.tarefas.fazer(
                            || sistema::escolher::pasta("Escolher a pasta do workspace", None),
                            |a, p| {
                                if let (Some(p), Some(r)) = (p, &mut a.registro) {
                                    match r.trazer(&p) {
                                        Ok(w) => a.abrir_workspace(&w.id),
                                        Err(e) => a.dizer_erro("", &format!("{e:#}")),
                                    }
                                }
                            },
                        );
                    }));
                }
                Botao::novo("Fechar").leve().ver(ui).clicked()
            })
        });
        if let Some(f) = fazer {
            f(app);
        }
        fica && !(fechar || saiu)
    }
}

fn menu_do_workspace(m: &mut pecas::Menu<'_>, w: &Workspace, i: usize, lista: &[Workspace], fazer: &mut Option<Box<dyn FnOnce(&mut Conduit)>>) {
    let id = w.id.clone();
    if m.item(Icone::Editar, "Renomear") {
        let (id, nome) = (id.clone(), w.nome.clone());
        *fazer = Some(Box::new(move |a| {
            a.mostrar(Pedir::novo("Renomear o workspace", "Nome", "Renomear").valor(nome).pronto(move |a: &mut Conduit, t, _| {
                a.no_registro(|r| r.renomear(&id, t.trim()));
            }));
        }));
    }
    m.sub(Icone::Ponto, "Cor", |m| {
        for (cor, nome) in CORES.iter().zip(["Cinza", "Verde", "Laranja", "Azul", "Vermelho", "Turquesa"]) {
            if m.com(Item::novo(None, nome).marcado(w.cor == *cor)) {
                let id = id.clone();
                *fazer = Some(Box::new(move |a| { let _ = a.no_registro(|r| r.colorir(&id, cor)); }));
            }
        }
    });
    if m.item(Icone::Copiar, "Duplicar") {
        let (id, nome) = (id.clone(), format!("{} cópia", w.nome));
        *fazer = Some(Box::new(move |a| {
            a.gravar_ja();
            a.mostrar(Pedir::novo("Duplicar o workspace", "Nome da cópia", "Duplicar").texto("O histórico e os segredos não vão junto.").valor(nome).pronto(move |a: &mut Conduit, t, _| {
                a.no_registro(|r| r.duplicar(&id, t.trim()).map(|_| ()));
            }));
        }));
    }
    if m.item(Icone::Gaveta, "Guardar uma cópia agora") {
        let w = w.clone();
        *fazer = Some(Box::new(move |a| {
            a.gravar_ja();
            let raiz = a.raiz.clone();
            a.tarefas.fazer(
                move || workspaces::guardar_copia(&raiz, &w).map_err(|e| format!("{e:#}")),
                |a, r| match r {
                    Ok(p) => a.dizer_com(TomDoRecado::Certo, "Cópia guardada.", "Mostrar", move |_| { let _ = sistema::mostrar_na_pasta(&p); }),
                    Err(e) => a.dizer_erro("Não consegui copiar", &e),
                },
            );
        }));
    }
    if m.item(Icone::Pasta, "Abrir a pasta") {
        sistema::abrir_caminho(&w.pasta);
    }
    let ids: Vec<String> = lista.iter().map(|w| w.id.clone()).collect();
    if lista.len() > 1 {
        m.separar();
        for (nome, para, icone) in [("Subir", i.checked_sub(1), Icone::FlechaCima), ("Descer", Some(i + 1).filter(|j| *j < lista.len()), Icone::FlechaBaixo)] {
            if m.com(Item::novo(icone, nome).desligado_se(para.is_none().then_some("Já está na ponta"))) {
                let mut ids = ids.clone();
                ids.swap(i, para.unwrap());
                *fazer = Some(Box::new(move |a| { let _ = a.no_registro(|r| r.ordenar(&ids)); }));
            }
        }
    }
    m.separar();
    if m.com(Item::novo(Icone::Lixeira, "Tirar da lista").perigo()) {
        let nome = w.nome.clone();
        *fazer = Some(Box::new(move |a| {
            a.mostrar(Pergunta::nova(format!("Tirar {nome}"), "Ele sai da lista e a pasta continua no disco. Criar um workspace com o mesmo nome traz tudo de volta.", "Tirar").perigo().caixa("Mover a pasta para a lixeira do Conduit", false).sim(move |a: &mut Conduit, lixeira| a.tirar_workspace(&id, lixeira)));
        }));
    }
}

impl Conduit {
    pub fn no_registro(&mut self, f: impl FnOnce(&mut workspaces::Registro) -> anyhow::Result<()>) -> bool {
        let Some(r) = &mut self.registro else { return false };
        let feito = f(r);
        if let (Some(w), Some(r)) = (&mut self.ws, &self.registro)
            && let Some(n) = r.achar(&w.w.id)
        {
            w.w = n;
        }
        if let Err(e) = &feito {
            self.dizer_erro("", &format!("{e:#}"));
        }
        feito.is_ok()
    }

    fn tirar_workspace(&mut self, id: &str, lixeira: bool) {
        let era_este = self.ws.as_ref().is_some_and(|w| w.w.id == id);
        if era_este {
            self.largar_workspace();
        }
        let mut foi = None;
        self.no_registro(|r| r.tirar(id, lixeira).map(|p| foi = p));
        if id == "exemplos" {
            // Quem tirou os exemplos não quer que eles voltem sozinhos.
            let p = self.raiz.join("preferencias.json");
            let mut v: serde_json::Value = base::dados::ler(&p);
            if !v.is_object() {
                v = serde_json::json!({});
            }
            v["exemplosDispensados"] = true.into();
            let _ = base::dados::gravar(&p, &v);
        }
        if era_este {
            match self.registro.as_ref().and_then(|r| r.ativo()) {
                Some(w) => self.abrir_workspace(&w.id),
                None => self.sem_ws.clear(),
            }
        }
        if let Some(p) = foi {
            self.dizer_com(TomDoRecado::Info, "A pasta foi para a lixeira do Conduit.", "Mostrar", move |_| { let _ = sistema::mostrar_na_pasta(&p); });
        }
    }

    // ---- importar ----

    /// Lê um arquivo ou pasta fora da janela, e mostra o que veio antes de pôr no workspace.
    pub fn importar(&mut self, p: &Path) {
        let p = p.to_path_buf();
        if workspaces::guarda_workspace(&p) {
            if let Some(r) = &mut self.registro {
                match r.trazer(&p) {
                    Ok(w) => self.abrir_workspace(&w.id),
                    Err(e) => self.dizer_erro("", &format!("{e:#}")),
                }
            }
            return;
        }
        self.tarefas.fazer(move || (formatos::importar(&p), p), |a, (r, p)| match r {
            Ok(z) => a.mostrar(Chegando::novo(z, p.file_name().unwrap_or_default().to_string_lossy().into_owned())),
            Err(e) => a.dizer_erro("Não consegui importar", &e),
        });
    }

    /// Um arquivo solto num request que manda arquivo entra nele.
    pub fn soltar_no_editor(&mut self, quais: &[PathBuf]) -> bool {
        let Some(e) = self.editor_atual() else { return false };
        match e.request.corpo.modo {
            Modo::Arquivo if quais.len() == 1 && quais[0].is_file() => e.request.corpo.arquivo = quais[0].to_string_lossy().into_owned(),
            Modo::Partes if quais.iter().all(|p| p.is_file()) => {
                for p in quais {
                    let mut l = crate::nucleo::modelo::Linha::nova("arquivo", p.to_string_lossy());
                    l.virar_arquivo(true);
                    e.request.corpo.partes.push(l);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn abrir_exportar(&mut self, id: Option<String>) {
        if self.arvore().collections.is_empty() {
            self.dizer(TomDoRecado::Aviso, "Não há nenhuma collection para exportar.");
            return;
        }
        // Uma pasta sai como se fosse uma collection.
        let lista: Vec<(No, bool)> = match id.as_ref().and_then(|i| self.no(i)) {
            Some(n) if !self.arvore().collections.iter().any(|c| c.id == n.id) => vec![(n.clone(), true)],
            _ => self.arvore().collections.iter().map(|c| (c.clone(), id.as_ref().is_none_or(|i| *i == c.id))).collect(),
        };
        self.mostrar(Exportar { lista, formato: Formato::Postman, ambientes: !self.arvore().ambientes.is_empty(), segredos: false });
    }
}

struct Importar {
    texto: String,
}

pub fn abrir_importar(app: &mut Conduit) {
    app.mostrar(Importar { texto: String::new() });
}

impl Dialogo<Conduit> for Importar {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let mut fica = true;
        let alto = teto(ctx, 420.).min(220.);
        let (fechar, saiu) = Janela::nova("importar", "Importar").icone(Icone::Baixar, c.marca).largura(560.).ver(ctx, |ui| {
            pecas::paragrafo(ui, "Postman, Insomnia, Bruno, OpenAPI, Swagger, HAR do navegador ou cURL. O formato é descoberto sozinho, e dá para arrastar o arquivo para a janela.", normal(13.5), c.suave);
            ui.add_space(6.);
            ui.horizontal(|ui| {
                if Botao::novo("Escolher arquivo").icone(Icone::Arquivo).ver(ui).clicked() {
                    app.tarefas.fazer(|| sistema::escolher::arquivos("Escolher o que importar", None, &[]), |a, v| v.iter().for_each(|p| a.importar(p)));
                    fica = false;
                }
                if Botao::novo("Escolher pasta").icone(Icone::Pasta).dica("Uma collection do Bruno, ou um workspace do Conduit").ver(ui).clicked() {
                    app.tarefas.fazer(|| sistema::escolher::pasta("Escolher a pasta", None), |a, p| { let _ = p.map(|p| a.importar(&p)); });
                    fica = false;
                }
            });
            rotulo(ui, "Ou cole o conteúdo aqui");
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), alto), Sense::hover());
            ui.painter().rect(r, 10, c.fundo, Stroke::new(1., c.linha), egui::StrokeKind::Inside);
            Folha { dica: "Um cURL, ou o texto de um arquivo exportado", nome: "Conteúdo", ..Default::default() }.ver(ui, Id::unique("colar para importar"), r.shrink(1.), &mut self.texto);
            rodape(ui, |ui| {
                if Botao::novo("Importar o texto").principal().desligado_se(self.texto.trim().is_empty().then_some("Cole algo primeiro")).ver(ui).clicked() {
                    fica = !receber_texto(app, &self.texto);
                }
                Botao::novo("Fechar").leve().ver(ui).clicked()
            })
        });
        fica && !(fechar || saiu)
    }
}

/// Um comando vira aba. O resto é tratado como arquivo.
fn receber_texto(app: &mut Conduit, t: &str) -> bool {
    if curl::parece(t) {
        match curl::ler(t) {
            Ok(l) => {
                abrir_do_comando(app, l);
                return true;
            }
            Err(e) => {
                app.dizer_erro("Não entendi o comando", &e);
                return false;
            }
        }
    }
    match formatos::importar_texto(t, "Colada") {
        Ok(z) => {
            app.mostrar(Chegando::novo(z, "o texto colado".into()));
            true
        }
        Err(e) => {
            app.dizer_erro("Não consegui importar", &e);
            false
        }
    }
}

fn abrir_do_comando(app: &mut Conduit, l: curl::Lido) {
    let t = curl::resumo(&l.request);
    app.abrir_solto("Do cURL", l.request);
    app.dizer(TomDoRecado::Certo, if l.ignorados.is_empty() { t } else { format!("{t}. Deixei de fora {}.", l.ignorados.join(", ")) });
}

struct Colar {
    texto: String,
    chave: Option<u64>,
    focar: bool,
}

pub fn abrir_colar(app: &mut Conduit) {
    let chave = app.editor_atual().is_some().then_some(app.atual);
    app.mostrar(Colar { texto: String::new(), chave, focar: true });
}

impl Dialogo<Conduit> for Colar {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let alto = teto(ctx, 330.).min(260.);
        let lido = (!self.texto.trim().is_empty()).then(|| curl::ler(&self.texto));
        let (mut novo, mut aqui) = (false, false);
        let (fechar, saiu) = Janela::nova("colar", "Colar um cURL").icone(Icone::Terminal, c.marca).largura(620.).ver(ctx, |ui| {
            pecas::paragrafo(ui, "Também entende o fetch e o cURL que o navegador copia, nas versões de Linux e de Windows.", normal(13.5), c.suave);
            ui.add_space(4.);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), alto), Sense::hover());
            ui.painter().rect(r, 10, c.fundo, Stroke::new(1., c.linha), egui::StrokeKind::Inside);
            let id = Id::unique("colar um curl");
            Folha { lingua: Linguagem::do_nome("bash"), dica: "curl https://servidor/caminho -H 'Accept: application/json'", nome: "Comando", ..Default::default() }.ver(ui, id, r.shrink(1.), &mut self.texto);
            if self.focar && ui.is_enabled() && !ui.is_sizing_pass() {
                self.focar = false;
                por_cursor(ui.ctx(), id, 0);
            }
            // Mostra enquanto se escreve o que vai sair.
            let (texto, cor) = match &lido {
                None => (String::new(), c.suave),
                Some(Ok(l)) => (if l.ignorados.is_empty() { curl::resumo(&l.request) } else { format!("{}. Fica de fora: {}", curl::resumo(&l.request), l.ignorados.join(", ")) }, c.bom.texto),
                Some(Err(e)) => (e.clone(), c.ruim.texto),
            };
            pecas::paragrafo(ui, texto, normal(12.5), cor);
            rodape(ui, |ui| {
                let falta = (!matches!(lido, Some(Ok(_)))).then_some("Cole um comando que eu entenda");
                if self.chave.is_some() {
                    aqui = Botao::novo("Pôr neste request").principal().desligado_se(falta).ver(ui).clicked();
                    novo = Botao::novo("Abrir em outra aba").desligado_se(falta).ver(ui).clicked();
                } else {
                    novo = Botao::novo("Abrir").principal().desligado_se(falta).ver(ui).clicked();
                }
                Botao::novo("Cancelar").leve().ver(ui).clicked()
            })
        });
        if let Some(Ok(l)) = lido {
            if novo {
                abrir_do_comando(app, l);
                return false;
            }
            if aqui && let Some(ch) = self.chave {
                // O editor sai da lista por um instante, para mexer nele e no app ao mesmo tempo.
                if let Some(i) = app.abas.iter().position(|a| a.chave == ch) {
                    let mut a = app.abas.remove(i);
                    if let Conteudo::Request(e) = &mut a.c {
                        app.colar_comando(ch, e, &self.texto);
                    }
                    app.abas.insert(i, a);
                }
                return false;
            }
        }
        !(fechar || saiu)
    }
}

/// O que foi lido, antes de entrar.
struct Chegando {
    trazido: Option<Trazido>,
    de: String,
    escolhidas: Vec<bool>,
    ambientes: bool,
}

impl Chegando {
    fn novo(z: Trazido, de: String) -> Self {
        Self { escolhidas: vec![true; z.collections.len()], ambientes: true, trazido: Some(z), de }
    }
}

/// Quantas credenciais vieram escritas nos arquivos.
fn credenciais(v: &[No]) -> usize {
    v.iter().map(|n| match (n.como_request(), n.como_grupo()) {
        (Some(r), _) => super::acesso::em_texto_puro(&r.auth).len(),
        (_, Some(g)) => super::acesso::em_texto_puro(&g.auth).len() + credenciais(&g.itens),
        _ => 0,
    }).sum()
}

impl Dialogo<Conduit> for Chegando {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let Some(z) = &self.trazido else { return false };
        let mut trazer = false;
        let alto = teto(ctx, 330.);
        let (fechar, saiu) = Janela::nova("chegando", format!("Do {}", z.formato.nome())).icone(Icone::Baixar, c.marca).largura(540.).ver(ctx, |ui| {
            pecas::paragrafo(ui, format!("Em {}: {}.", self.de, z.resumo()), normal(13.5), c.suave);
            ui.add_space(4.);
            rolagem(ui, "chegando", alto, |ui| {
                for (n, sim) in z.collections.iter().zip(&mut self.escolhidas) {
                    if caixa(ui, *sim, &format!("{}, {}", n.nome, quantos_requests(n.quantos())), &n.nome).clicked() {
                        *sim = !*sim;
                    }
                }
                if !z.ambientes.is_empty() {
                    let t = format!("{}: {}", plural(z.ambientes.len(), "ambiente", "ambientes"), z.ambientes.iter().map(|a| a.nome.as_str()).collect::<Vec<_>>().join(", "));
                    if caixa(ui, self.ambientes, &t, "Ambientes").clicked() {
                        self.ambientes = !self.ambientes;
                    }
                }
                let n = credenciais(&z.collections);
                if n > 0 {
                    ui.add_space(6.);
                    pecas::faixa(ui, c.aviso, Icone::Cadeado, &format!("{} em texto puro. Na seção Acesso de cada request há um botão para levar ao cofre.", plural(n, "credencial veio", "credenciais vieram")), |_| {});
                }
                if !z.avisos.is_empty() {
                    ui.add_space(8.);
                    pecas::linha(ui, "O que não dá para trazer", media(13.), c.texto);
                    for a in &z.avisos {
                        pecas::paragrafo(ui, a.as_str(), normal(12.5), c.suave);
                    }
                }
            });
            rodape(ui, |ui| {
                let nada = !self.escolhidas.iter().any(|x| *x) && !(self.ambientes && !z.ambientes.is_empty());
                trazer = Botao::novo("Trazer").principal().desligado_se(nada.then_some("Marque algo para trazer")).ver(ui).clicked() || (!nada && base::moldura::entrou(ui));
                Botao::novo("Cancelar").leve().ver(ui).clicked()
            })
        });
        if trazer && let Some(mut z) = self.trazido.take() {
            let mut i = 0;
            z.collections.retain(|_| {
                i += 1;
                self.escolhidas[i - 1]
            });
            if !self.ambientes {
                z.ambientes.clear();
            }
            let n: usize = z.collections.iter().map(No::quantos).sum();
            if let Some(e) = app.mudar(|a| formatos::aplicar(a, z)) {
                app.lateral.mostrar = e.collections.first().cloned();
                app.vista = super::Vista::Requests;
                let mut t = format!("Vieram {}", quantos_requests(n));
                if !e.ambientes.is_empty() {
                    t.push_str(&format!(" e {}", plural(e.ambientes.len(), "ambiente", "ambientes")));
                }
                if e.renomeados > 0 {
                    t.push_str(". O que já tinha o mesmo nome ganhou um número");
                }
                let (cs, es) = (e.collections, e.ambientes);
                app.dizer_com(TomDoRecado::Certo, format!("{t}."), "Desfazer", move |a: &mut Conduit| {
                    a.mudar(|t| {
                        t.collections.retain(|c| !cs.contains(&c.id));
                        t.ambientes.retain(|e| !es.contains(&e.id));
                    });
                    a.acompanhar_a_arvore();
                });
            }
            return false;
        }
        !(fechar || saiu)
    }
}

// ---- exportar ----

struct Exportar {
    lista: Vec<(No, bool)>,
    formato: Formato,
    ambientes: bool,
    segredos: bool,
}

impl Dialogo<Conduit> for Exportar {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let mut vai = false;
        let quantos = app.arvore().ambientes.len();
        let alto = teto(ctx, 560.);
        let (fechar, saiu) = Janela::nova("exportar", "Exportar").icone(Icone::Enviar, c.marca).largura(540.).ver(ctx, |ui| {
            for f in Formato::SAIDA {
                if pecas::opcao(ui, self.formato == f, f.nome(), f.descricao()).clicked() {
                    self.formato = f;
                }
            }
            rotulo(ui, "O que vai");
            rolagem(ui, "exportar", alto.min(self.lista.len() as f32 * 32. + 4.).max(36.), |ui| {
                for (n, sim) in &mut self.lista {
                    if caixa(ui, *sim, &format!("{}, {}", n.nome, quantos_requests(n.quantos())), &n.nome).clicked() {
                        *sim = !*sim;
                    }
                }
            });
            if quantos > 0 && caixa(ui, self.ambientes, &format!("Junto com {}", plural(quantos, "ambiente", "ambientes")), "").clicked() {
                self.ambientes = !self.ambientes;
            }
            if caixa(ui, self.segredos, "Com senhas e tokens à mostra", "").clicked() {
                self.segredos = !self.segredos;
            }
            if self.segredos {
                pecas::faixa(ui, c.ruim, Icone::Alerta, "Os segredos saem em texto puro no arquivo. Não mande para ninguém nem ponha no Git.", |_| {});
            }
            rodape(ui, |ui| {
                vai = Botao::novo("Escolher onde salvar").principal().desligado_se((!self.lista.iter().any(|l| l.1)).then_some("Marque uma collection")).ver(ui).clicked();
                Botao::novo("Cancelar").leve().ver(ui).clicked()
            })
        });
        if vai {
            let escolhidas: Vec<No> = self.lista.iter().filter(|l| l.1).map(|l| l.0.clone()).collect();
            let ambientes = if self.ambientes { app.arvore().ambientes.clone() } else { vec![] };
            let (f, segredos) = (self.formato, self.segredos);
            app.tarefas.fazer(
                move || {
                    let p = sistema::escolher::pasta("Salvar em qual pasta", Some(&sistema::documentos()))?;
                    let nome = if escolhidas.len() == 1 { escolhidas[0].nome.clone() } else { "collections".into() };
                    let slug = crate::nucleo::disco::slug(&nome);
                    // O Bruno é uma pasta, e os outros são arquivos.
                    let destino = crate::nucleo::sftp::destino_livre(&p, &match f {
                        Formato::Bruno => format!("{slug}-bruno"),
                        Formato::Postman if escolhidas.len() > 1 => format!("{slug}-postman"),
                        Formato::Postman => format!("{slug}.postman_collection.json"),
                        Formato::Insomnia => format!("{slug}.insomnia.json"),
                        _ => format!("{slug}.openapi.yaml"),
                    });
                    let v: Vec<&No> = escolhidas.iter().collect();
                    Some(formatos::exportar(&v, &ambientes, f, &destino, segredos).map(|a| (destino, a)))
                },
                |a, r| match r {
                    Some(Ok((p, avisos))) => {
                        let onde = p.clone();
                        a.dizer_com(TomDoRecado::Certo, format!("Exportado em {}.", sistema::curto(&p)), "Mostrar", move |_| { let _ = sistema::mostrar_na_pasta(&onde); });
                        if !avisos.is_empty() {
                            a.mostrar(base::moldura::Texto::novo("O que ficou de fora", avisos.join("\n")));
                        }
                    }
                    Some(Err(e)) => a.dizer_erro("Não consegui exportar", &e),
                    None => {}
                },
            );
        }
        !(fechar || saiu || vai)
    }
}

// ---- cookies ----

struct Cookies {
    busca: String,
}

pub fn abrir_cookies(app: &mut Conduit) {
    app.mostrar(Cookies { busca: String::new() });
}

impl Dialogo<Conduit> for Cookies {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let Some(w) = &mut app.ws else { return false };
        let antes = w.cookies.clone();
        let alto = teto(ctx, 250.);
        let mut novo = false;
        let (fechar, saiu) = Janela::nova("cookies", "Cookies").icone(Icone::Cereja, c.marca).largura(640.).ver(ctx, |ui| {
            pecas::paragrafo(ui, "Os que os servidores mandaram, e que voltam para eles nos próximos envios. Cada um só vai para o endereço dele.", normal(13.), c.suave);
            if w.cookies.total() == 0 {
                ui.add_space(14.);
                pecas::paragrafo(ui, "Nenhum cookie guardado neste workspace.", normal(13.5), c.apagado);
                ui.add_space(14.);
            } else {
                Campo::busca(&mut self.busca, "Procurar cookie ou endereço").limpavel().ver(ui);
                let q = self.busca.to_lowercase();
                rolagem(ui, "cookies", alto, |ui| {
                    for (host, nomes) in &mut w.cookies.0 {
                        if !q.is_empty() && !host.to_lowercase().contains(&q) && !nomes.keys().any(|n| n.to_lowercase().contains(&q)) {
                            continue;
                        }
                        ui.add_space(6.);
                        let mut fora = false;
                        ui.horizontal(|ui| {
                            pecas::linha(ui, host.as_str(), media(13.), c.texto);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| fora = Botao::so_icone(Icone::Lixeira, format!("Tirar os de {host}")).leve().pequeno().ver(ui).clicked());
                        });
                        let mut tirar = None;
                        for (n, v) in nomes.iter_mut() {
                            ui.horizontal(|ui| {
                                let l = ui.available_width();
                                let (r, _) = ui.allocate_exact_size(vec2(l * 0.32, 30.), Sense::hover());
                                escrever(ui.painter(), r.with_min_x(r.left() + 10.), n, mono(12.), c.suave);
                                Campo::novo(v, "vazio").mono().altura(28.).largura(ui.available_width() - 34.).id(Id::unique(("cookie", host, n))).ver(ui);
                                if Botao::so_icone(Icone::Fechar, format!("Tirar {n}")).leve().pequeno().ver(ui).clicked() {
                                    tirar = Some(n.clone());
                                }
                            });
                        }
                        if let Some(n) = tirar {
                            nomes.remove(&n);
                        }
                        if fora {
                            nomes.clear();
                        }
                    }
                });
            }
            rodape(ui, |ui| {
                novo = Botao::novo("Novo cookie").icone(Icone::Mais).ver(ui).clicked();
                if w.cookies.total() > 0 && Botao::novo("Tirar todos").leve().ver(ui).clicked() {
                    w.cookies.0.clear();
                }
                Botao::novo("Fechar").leve().ver(ui).clicked()
            })
        });
        w.cookies.0.retain(|_, m| !m.is_empty());
        if w.cookies != antes
            && let Err(e) = w.cookies.gravar(&w.w.pasta)
        {
            app.dizer_erro("Não consegui guardar os cookies", &format!("{e:#}"));
        }
        if novo {
            app.mostrar(Pedir::novo("Novo cookie", "Como o servidor manda", "Guardar").icone(Icone::Cereja).texto("Primeiro o endereço, depois o cookie. Por exemplo: api.exemplo.com sessao=abc").conferir(|t| t.trim().split_once(' ').is_none_or(|(_, c)| !c.contains('=')).then(|| "Falta o endereço, ou o nome=valor.".into())).pronto(|a: &mut Conduit, t, _| {
                if let (Some((h, x)), Some(w)) = (t.trim().split_once(' '), &mut a.ws) {
                    let (n, v) = x.trim().split_once('=').unwrap_or((x, ""));
                    w.cookies.0.entry(h.to_lowercase()).or_default().insert(n.trim().into(), v.trim().into());
                    let _ = w.cookies.gravar(&w.w.pasta);
                }
            }));
        }
        !(fechar || saiu)
    }
}

// ---- certificados ----

struct Certificados {
    lista: Vec<(Certificado, String)>,
    ca: String,
    conferidos: std::collections::HashMap<(String, String), Result<String, String>>,
}

pub fn abrir_certificados(app: &mut Conduit) {
    let guardados = app.ws.as_ref().and_then(|w| w.cofre(&app.conta).ler().ok()).unwrap_or_default();
    let a = app.arvore();
    let lista = a.certificados.iter().map(|c| (c.clone(), guardados.get(&senha_do_certificado(&c.host)).cloned().unwrap_or_default())).collect();
    let ca = a.ca.clone();
    app.mostrar(Certificados { lista, ca, conferidos: Default::default() });
}

impl Dialogo<Conduit> for Certificados {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let raiz = app.ws.as_ref().map(|w| w.w.pasta.clone()).unwrap_or_default();
        let mut salvar = false;
        let alto = teto(ctx, 330.);
        let (fechar, saiu) = Janela::nova("certificados", "Certificados").icone(Icone::Cadeado, c.marca).largura(640.).firme().ver(ctx, |ui| {
            pecas::paragrafo(ui, "Para APIs que pedem um certificado seu. Aceita .pfx, .p12 e .pem com a chave junto. Nada precisa ser instalado no sistema.", normal(13.), c.suave);
            ui.add_space(4.);
            let mut tirar = None;
            rolagem(ui, "certificados", alto, |ui| {
                for (i, (x, senha)) in self.lista.iter_mut().enumerate() {
                    egui::Frame::new().fill(com_alfa(c.realce, 0.6)).corner_radius(12).inner_margin(10).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            pecas::interruptor(ui, &mut x.ligado, &format!("Usar o certificado de {}", x.host));
                            let l = ui.available_width();
                            Campo::novo(&mut x.host, "api.exemplo.com ou *.exemplo.com").mono().largura(l - 36.).id(Id::unique(("cert host", i))).ver(ui);
                            if Botao::so_icone(Icone::Lixeira, "Tirar este certificado").leve().ver(ui).clicked() {
                                tirar = Some(i);
                            }
                        });
                        ui.horizontal(|ui| {
                            let id = Id::unique(("cert", i));
                            if let Some(a) = arquivo_que_veio(ui, id) {
                                x.arquivo = a;
                            }
                            let l = ui.available_width();
                            Campo::novo(&mut x.arquivo, "Arquivo do certificado").mono().largura(l * 0.6 - 112.).id(id.with("arquivo")).ver(ui);
                            if Botao::novo("Escolher").ver(ui).clicked() {
                                pedir_arquivo(ui, id);
                            }
                            Campo::novo(senha, "senha do arquivo").senha(true).largura(ui.available_width()).id(id.with("senha")).ver(ui);
                        });
                        if !x.arquivo.trim().is_empty() {
                            let r = self.conferidos.entry((x.arquivo.clone(), senha.clone())).or_insert_with(|| {
                                let b = std::fs::read(crate::nucleo::envio::caminho(&raiz, &x.arquivo)).map_err(|e| format!("Não consegui ler o arquivo: {e}"))?;
                                let k = x509::ler(&b, senha).map_err(|e| format!("{e:#}"))?;
                                let f = k.cadeia.first().and_then(|c| x509::ficha(c).ok());
                                Ok(f.map_or("Certificado certo.".into(), |f| format!("{}, vale até {}", f.nome(), base::texto::data_e_hora(f.ate))))
                            });
                            let (t, cor) = match r {
                                Ok(t) => (t.clone(), c.bom.texto),
                                Err(e) => (e.clone(), c.ruim.texto),
                            };
                            pecas::paragrafo(ui, t, normal(12.), cor);
                        }
                    });
                    ui.add_space(6.);
                }
                if Botao::novo("Novo certificado").icone(Icone::Mais).ver(ui).clicked() {
                    self.lista.push((Certificado { host: String::new(), arquivo: String::new(), ligado: true, cru: Default::default() }, String::new()));
                }
                ui.add_space(8.);
                rotulo(ui, "Autoridade própria, para servidores internos");
                ui.horizontal(|ui| {
                    let id = Id::unique("ca");
                    if let Some(a) = arquivo_que_veio(ui, id) {
                        self.ca = a;
                    }
                    let l = ui.available_width();
                    Campo::novo(&mut self.ca, "Arquivo .pem ou .crt, além das que o sistema já confia").mono().largura(l - 112.).id(id.with("arquivo")).ver(ui);
                    if Botao::novo("Escolher").ver(ui).clicked() {
                        pedir_arquivo(ui, id);
                    }
                });
            });
            if let Some(i) = tirar {
                self.lista.remove(i);
            }
            rodape(ui, |ui| {
                salvar = Botao::novo("Salvar").principal().ver(ui).clicked();
                Botao::novo("Cancelar").leve().ver(ui).clicked()
            })
        });
        if salvar {
            self.lista.retain(|(x, _)| !x.host.trim().is_empty() || !x.arquivo.trim().is_empty());
            let antigos: Vec<String> = app.arvore().certificados.iter().map(|c| c.host.clone()).collect();
            let mut segredos: Vec<(String, String)> = antigos.iter().filter(|h| !self.lista.iter().any(|(x, _)| x.host == **h)).map(|h| (senha_do_certificado(h), String::new())).collect();
            segredos.extend(self.lista.iter().map(|(x, s)| (senha_do_certificado(&x.host), s.clone())));
            app.guardar_no_cofre(segredos);
            let (lista, ca) = (self.lista.iter().map(|(x, _)| x.clone()).collect(), self.ca.trim().to_owned());
            app.mudar(|a| (a.certificados, a.ca) = (lista, ca));
            app.dizer(TomDoRecado::Certo, "Certificados salvos.");
            return false;
        }
        !(fechar || saiu)
    }
}
