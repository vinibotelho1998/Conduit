//! As abas abertas, a escolha do ambiente e o que volta na próxima abertura.
use super::{Conduit, Pedido, Vista, ambiente, arquivos, comparar, editor::Editor, envios, escrita, grupo, rodar, tecla_de};
use crate::nucleo::{
    modelo::{No, Request},
    variaveis::Escopo,
    workspaces,
};
use base::{
    cor::{com_alfa, misturar, oklch},
    dados,
    icones::{self, Icone},
    moldura::ComMoldura,
    pecas::{self, Botao, Campo, Item, cortado, escrever, menu_de_contexto, menu_do_botao, pintar_ilha, vazio},
    tema::{cores, media, mono, mono_forte, normal},
};
use egui::{Align, Color32, CornerRadius, CursorIcon, Layout, PointerButton, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use serde_json::{Value, json};

pub enum Conteudo {
    Request(Box<Editor>),
    Grupo(Box<grupo::Tela>),
    Ambiente(Box<ambiente::Tela>),
    Envio(Box<envios::Tela>),
    Arquivos(Box<arquivos::Tela>),
    Rodar(Box<rodar::Tela>),
    Comparar(Box<comparar::Tela>),
}

pub struct Aba {
    pub chave: u64,
    pub c: Conteudo,
}

impl Aba {
    pub fn editor(&self) -> Option<&Editor> {
        if let Conteudo::Request(e) = &self.c { Some(e) } else { None }
    }
    pub fn editor_mut(&mut self) -> Option<&mut Editor> {
        if let Conteudo::Request(e) = &mut self.c { Some(e) } else { None }
    }
    /// Cancela o que a aba estiver fazendo.
    pub fn parar(&mut self) {
        match &mut self.c {
            Conteudo::Request(e) => e.envio.iter().for_each(|x| x.parar.agora()),
            Conteudo::Rodar(r) => r.parar.agora(),
            Conteudo::Arquivos(a) => a.fechar(),
            _ => {}
        }
    }
}

/// A cor de cada método, a mesma em todo o app.
pub fn cor_do_metodo(m: &str) -> Color32 {
    let c = cores();
    let matiz = match m {
        "GET" => 155.,
        "POST" => 78.,
        "PUT" => 250.,
        "PATCH" => 305.,
        "DELETE" => 25.,
        _ => return c.suave,
    };
    oklch(if c.escuro { 0.77 } else { 0.52 }, 0.125, matiz)
}

/// O método em poucas letras, para caber numa coluna estreita.
pub fn metodo_curto(m: &str) -> &str {
    match m {
        "DELETE" => "DEL",
        "OPTIONS" => "OPT",
        "PATCH" => "PTCH",
        m if m.len() > 5 => &m[..m.char_indices().nth(4).map_or(m.len(), |(i, _)| i)],
        m => m,
    }
}

pub fn cor_do_ambiente(nome: &str) -> Color32 {
    let n = base::texto::sem_acento(nome);
    let c = cores();
    // Produção em vermelho, para ninguém mandar um DELETE nela sem notar.
    let matiz = if n.contains("prod") || n == "prd" {
        25.
    } else if ["hom", "qa", "stag", "test", "hml", "beta"].iter().any(|p| n.contains(p)) {
        80.
    } else if ["local", "dev", "desenv"].iter().any(|p| n.contains(p)) {
        155.
    } else {
        250.
    };
    oklch(if c.escuro { 0.75 } else { 0.56 }, 0.14, matiz)
}

const ALTURA: f32 = 38.;

impl Conduit {
    pub fn aba(&self) -> Option<&Aba> {
        self.abas.iter().find(|a| a.chave == self.atual)
    }
    pub fn aba_mut(&mut self) -> Option<&mut Aba> {
        self.abas.iter_mut().find(|a| a.chave == self.atual)
    }
    pub fn editor_atual(&mut self) -> Option<&mut Editor> {
        self.aba_mut().and_then(Aba::editor_mut)
    }
    pub fn editor_de(&mut self, chave: u64) -> Option<&mut Editor> {
        self.abas.iter_mut().find(|a| a.chave == chave).and_then(Aba::editor_mut)
    }

    /// Abre ao lado da atual e vai para ela.
    pub fn por_aba(&mut self, c: Conteudo) -> u64 {
        let chave = self.nova_chave();
        let i = self.abas.iter().position(|a| a.chave == self.atual).map_or(self.abas.len(), |i| i + 1);
        self.abas.insert(i, Aba { chave, c });
        self.atual = chave;
        self.guardar_logo();
        chave
    }

    fn achar_aba(&mut self, id: &str) -> bool {
        let achada = self.abas.iter().find(|a| super::e_do_no(&a.c, id)).map(|a| a.chave);
        if let Some(c) = achada {
            self.atual = c;
            self.guardar_logo();
        }
        achada.is_some()
    }

    pub fn abrir_request(&mut self, id: &str) {
        self.lateral.mostrar = Some(id.to_owned());
        if self.achar_aba(id) {
            return;
        }
        let Some((n, r)) = self.no(id).and_then(|n| Some((n.nome.clone(), n.como_request()?.clone()))) else { return };
        let mut e = Editor::novo(id, &n, r);
        if let Some(r) = self.ws.as_mut().and_then(|w| w.rascunhos.remove(id)) {
            e.trocar(r);
        }
        self.por_aba(Conteudo::Request(Box::new(e)));
    }

    pub fn abrir_solto(&mut self, nome: &str, r: Request) -> u64 {
        let id = crate::nucleo::modelo::novo_id("solto");
        let mut e = Editor::novo(&id, nome, r);
        e.solto = true;
        e.conferir();
        self.por_aba(Conteudo::Request(Box::new(e)))
    }

    pub fn abrir_grupo(&mut self, id: &str) {
        if !self.achar_aba(id) && self.no(id).is_some_and(|n| !n.e_request()) {
            self.por_aba(Conteudo::Grupo(Box::new(grupo::Tela::nova(id))));
        }
    }

    pub fn abrir_ambiente(&mut self, id: &str) {
        if !self.achar_aba(id) {
            self.por_aba(Conteudo::Ambiente(Box::new(ambiente::Tela::nova(id))));
        }
    }

    // ---- fechar ----

    pub fn fechar_aba(&mut self, chave: u64) {
        let Some(a) = self.abas.iter().find(|a| a.chave == chave) else { return };
        if let Some(e) = a.editor().filter(|e| e.sujo) {
            // O que é de um request da árvore continua guardado como rascunho.
            if e.solto && !(e.request.url.trim().is_empty() && e.request.corpo.texto.trim().is_empty()) {
                let nome = e.nome.clone();
                self.mostrar(base::moldura::Pergunta::nova("Este request não foi salvo", format!("{nome} não está em nenhuma collection. Fechar joga fora o que há nele."), "Fechar sem salvar").perigo().sim(move |a: &mut Self, _| a.fechar_ja(chave)));
                return;
            }
        }
        self.fechar_ja(chave);
    }

    pub fn fechar_ja(&mut self, chave: u64) {
        let Some(i) = self.abas.iter().position(|a| a.chave == chave) else { return };
        let mut a = self.abas.remove(i);
        a.parar();
        if let Conteudo::Request(e) = &a.c
            && !e.solto
        {
            self.fechadas.push(e.id.clone());
            if e.sujo
                && let Some(w) = &mut self.ws
            {
                w.rascunhos.insert(e.id.clone(), e.request.clone());
                self.lateral.mudou = true;
            }
        }
        if self.atual == chave {
            self.atual = self.abas.get(i).or_else(|| self.abas.last()).map_or(0, |a| a.chave);
        }
        self.guardar_logo();
    }

    pub fn fechar_outras(&mut self, chave: u64) {
        for c in self.abas.iter().map(|a| a.chave).filter(|c| *c != chave).collect::<Vec<_>>() {
            self.fechar_aba(c);
        }
    }

    pub fn aba_ao_lado(&mut self, passo: i32) {
        let n = self.abas.len() as i32;
        if let Some(i) = self.abas.iter().position(|a| a.chave == self.atual) {
            self.atual = self.abas[((i as i32 + passo + n) % n) as usize].chave;
            self.guardar_logo();
        }
    }

    // ---- guardar e trazer ----

    pub fn guardar_telas(&mut self) {
        self.guardar_telas_em = None;
        let mut lista = Vec::new();
        let mut atual = 0;
        for a in &self.abas {
            let v = match &a.c {
                Conteudo::Request(e) if e.solto => {
                    let m = No::request(e.nome.clone(), e.request.clone()).para_mapa(0, &mut |_, _| {});
                    json!({"t": "solto", "nome": e.nome, "request": m})
                }
                Conteudo::Request(e) => json!({"t": "request", "id": e.id, "s": e.secao as u8}),
                Conteudo::Grupo(g) => json!({"t": "grupo", "id": g.id}),
                Conteudo::Ambiente(e) => json!({"t": "ambiente", "id": e.id}),
                Conteudo::Arquivos(e) => json!({"t": "servidor", "id": e.perfil.id, "pasta": e.pasta}),
                _ => continue,
            };
            if a.chave == self.atual {
                atual = lista.len();
            }
            lista.push(v);
        }
        let Some(w) = &mut self.ws else { return };
        let mut r = w.rascunhos.clone();
        r.extend(self.abas.iter().filter_map(Aba::editor).filter(|e| e.sujo && !e.solto).map(|e| (e.id.clone(), e.request.clone())));
        let telas = json!({"vista": self.vista, "atual": atual, "abas": lista});
        let feito = workspaces::gravar_rascunhos(&w.w.pasta, &r).and_then(|()| dados::gravar(&w.w.pasta.join(".conduit/telas.json"), &telas));
        self.lateral.rascunhos_vistos = std::fs::metadata(w.w.pasta.join(".conduit/rascunhos.json")).and_then(|m| m.modified()).ok();
        if let Err(e) = feito {
            self.dizer_erro("Não consegui guardar os rascunhos", &format!("{e:#}"));
        }
    }

    pub fn trazer_telas(&mut self) {
        let Some(w) = &self.ws else { return };
        let t: Value = dados::ler(&w.w.pasta.join(".conduit/telas.json"));
        self.lateral.rascunhos_vistos = std::fs::metadata(w.w.pasta.join(".conduit/rascunhos.json")).and_then(|m| m.modified()).ok();
        self.vista = serde_json::from_value(t["vista"].clone()).unwrap_or_default();
        let mut chaves = Vec::new();
        for v in t["abas"].as_array().into_iter().flatten() {
            let id = v["id"].as_str().unwrap_or_default();
            let antes = self.abas.len();
            // Cada uma no fim, para voltarem na mesma ordem.
            self.atual = self.abas.last().map_or(0, |a| a.chave);
            match v["t"].as_str().unwrap_or_default() {
                "request" => {
                    self.abrir_request(id);
                    if let Some(e) = self.editor_atual().filter(|e| e.id == id) {
                        e.secao = super::editor::Secao::de(v["s"].as_u64().unwrap_or(0));
                    }
                }
                "solto" => {
                    if let Some(r) = v["request"].as_object().and_then(|m| No::de_mapa(m.clone(), "solto", true).0.como_request().cloned()) {
                        self.abrir_solto(v["nome"].as_str().unwrap_or("Novo request"), r);
                    }
                }
                "grupo" => self.abrir_grupo(id),
                "ambiente" if id == crate::nucleo::variaveis::GLOBAIS || self.arvore().ambientes.iter().any(|a| a.id == id) => self.abrir_ambiente(id),
                "servidor" => self.abrir_servidor(id, false, v["pasta"].as_str()),
                _ => {}
            }
            chaves.push(if self.abas.len() > antes { self.atual } else { 0 });
        }
        let i = t["atual"].as_u64().unwrap_or(0) as usize;
        self.atual = chaves.get(i).copied().filter(|c| *c > 0).or_else(|| self.abas.first().map(|a| a.chave)).unwrap_or(0);
        // Rascunho de um request que ninguém tinha aberto não some: ele abre de novo na aba dele.
        self.lateral.mostrar = self.aba().and_then(Aba::editor).map(|e| e.id.clone());
        self.guardar_telas_em = None;
    }

    /// Depois que a árvore mudou por fora ou por exclusão, as abas acompanham.
    pub fn acompanhar_a_arvore(&mut self) {
        let Some(w) = &self.ws else { return };
        let arvore = w.arvore.clone();
        self.lateral.mudou = true;
        let mut fora = Vec::new();
        for a in &mut self.abas {
            match &mut a.c {
                Conteudo::Request(e) if !e.solto => match arvore.no(&e.id).and_then(|n| Some((n.nome.clone(), n.como_request()?.clone()))) {
                    Some((nome, r)) => e.acompanhar(nome, r),
                    // Com alteração por salvar, a aba fica e o request vira solto.
                    None if e.sujo => e.solto = true,
                    None => fora.push(a.chave),
                },
                Conteudo::Grupo(g) if arvore.no(&g.id).is_none() => fora.push(a.chave),
                Conteudo::Ambiente(e) if e.id != crate::nucleo::variaveis::GLOBAIS && !arvore.ambientes.iter().any(|x| x.id == e.id) => fora.push(a.chave),
                Conteudo::Rodar(r) if arvore.no(&r.id).is_none() => fora.push(a.chave),
                _ => {}
            }
        }
        for c in fora {
            self.fechar_ja(c);
        }
    }

    // ---- desenho ----

    fn cara_da_aba(&self, a: &Aba) -> (Option<(String, Color32)>, Icone, String, bool) {
        let c = cores();
        match &a.c {
            Conteudo::Request(e) => (Some((metodo_curto(&e.request.metodo).to_owned(), cor_do_metodo(&e.request.metodo))), Icone::FlechaDireita, e.nome.clone(), e.sujo),
            Conteudo::Grupo(g) => (None, if self.arvore().collections.iter().any(|n| n.id == g.id) { Icone::Cubo } else { Icone::Pasta }, self.no(&g.id).map(|n| n.nome.clone()).unwrap_or_default(), false),
            Conteudo::Ambiente(e) => (None, Icone::Globo, if e.id == crate::nucleo::variaveis::GLOBAIS { "Globais".into() } else { self.arvore().ambientes.iter().find(|x| x.id == e.id).map(|x| x.nome.clone()).unwrap_or_default() }, false),
            Conteudo::Envio(e) => (Some((metodo_curto(&e.metodo).to_owned(), c.suave)), Icone::Historico, e.nome.clone(), false),
            Conteudo::Arquivos(e) => (None, Icone::Disco, e.perfil.nome.clone(), false),
            Conteudo::Rodar(r) => (None, Icone::Tocar, r.nome.clone(), false),
            Conteudo::Comparar(_) => (None, Icone::Trocar, "Comparar".into(), false),
        }
    }

    pub fn ver_abas(&mut self, ui: &mut Ui, onde: Rect) {
        let tira = onde.with_max_y(onde.top() + ALTURA);
        let corpo = onde.with_min_y(tira.bottom());
        pintar_ilha(ui.painter(), corpo);
        let direita = self.ver_escolha_de_ambiente(ui, tira);
        self.ver_tira(ui, tira.with_max_x(direita - 8.), corpo);
        let dentro = corpo.shrink(1.);
        let Some(i) = self.abas.iter().position(|a| a.chave == self.atual) else {
            self.ver_sem_aba(ui, dentro);
            return;
        };
        // A aba sai da lista enquanto se desenha, para poder mexer no app inteiro.
        let mut a = self.abas.remove(i);
        let mut u = ui.new_child(UiBuilder::new().id_salt(("aba", a.chave)).max_rect(dentro).layout(Layout::top_down(Align::Min)));
        u.set_clip_rect(ui.clip_rect().intersect(dentro));
        match &mut a.c {
            Conteudo::Request(e) => self.ver_editor(&mut u, dentro, a.chave, e),
            Conteudo::Grupo(g) => self.ver_grupo(&mut u, dentro, g),
            Conteudo::Ambiente(e) => self.ver_ambiente(&mut u, dentro, e),
            Conteudo::Envio(e) => self.ver_envio(&mut u, dentro, e),
            Conteudo::Arquivos(e) => self.ver_arquivos(&mut u, dentro, a.chave, e),
            Conteudo::Rodar(r) => self.ver_rodar(&mut u, dentro, a.chave, r),
            Conteudo::Comparar(e) => self.ver_comparar(&mut u, dentro, e),
        }
        let i = i.min(self.abas.len());
        self.abas.insert(i, a);
    }

    fn ver_sem_aba(&mut self, ui: &mut Ui, onde: Rect) {
        let mut p = None;
        pecas::dentro(ui, onde, |ui| {
            let vazia = self.arvore().total() == 0;
            let texto = if vazia { "Crie um request, cole um cURL ou importe do Postman, Insomnia, Bruno, OpenAPI ou HAR." } else { "Escolha um request na lateral, ou ache qualquer um com Ctrl+P." };
            vazio(ui, Icone::Enviar, if vazia { "Este workspace está vazio" } else { "Nenhuma aba aberta" }, texto, |ui| {
                if Botao::novo("Novo request").icone(Icone::Mais).principal().dica("").atalho(tecla_de(&Pedido::NovoRequest)).ver(ui).clicked() {
                    p = Some(Pedido::NovoRequest);
                }
                if Botao::novo("Importar").icone(Icone::Baixar).ver(ui).clicked() {
                    p = Some(Pedido::Importar);
                }
            });
        });
        if let Some(p) = p {
            self.pedir(p);
        }
    }

    fn ver_tira(&mut self, ui: &mut Ui, tira: Rect, corpo: Rect) {
        let c = cores();
        let p = ui.painter().clone();
        let livre = Rect::from_min_max(pos2(tira.left() + 14., tira.top()), pos2(tira.right() - 66., tira.bottom()));
        let n = self.abas.len();
        let caras: Vec<_> = self.abas.iter().map(|a| self.cara_da_aba(a)).collect();
        let mut larguras: Vec<f32> = caras
            .iter()
            .map(|(m, _, nome, _)| {
                let l = |t: &str, f| p.layout_no_wrap(t.to_owned(), f, c.texto).size().x;
                (l(nome, normal(13.)) + m.as_ref().map_or(22., |(m, _)| l(m, mono_forte(10.)) + 7.) + 46.).clamp(96., 230.)
            })
            .collect();
        let soma: f32 = larguras.iter().sum();
        if soma > livre.width() && n > 0 {
            // Encolhe as maiores primeiro, até um tamanho em que ainda dá para ler.
            let mut teto = 230.;
            while teto > 92. && larguras.iter().map(|l| l.min(teto)).sum::<f32>() > livre.width() {
                teto -= 4.;
            }
            larguras.iter_mut().for_each(|l| *l = l.min(teto));
        }
        // Quando nem assim cabem, começa de onde a atual aparece.
        let atual = self.abas.iter().position(|a| a.chave == self.atual).unwrap_or(0);
        let mut de = self.lateral.primeira_aba.min(atual);
        while de < atual && larguras[de..=atual].iter().sum::<f32>() > livre.width() {
            de += 1;
        }
        while de > 0 && larguras[de - 1..].iter().sum::<f32>() <= livre.width() {
            de -= 1;
        }
        self.lateral.primeira_aba = de;

        let mut x = livre.left();
        let (mut ir, mut fechar, mut outras, mut pedido, mut levar) = (None, None, None, None, None);
        let mut cabem = true;
        for i in de..n {
            let r = Rect::from_min_size(pos2(x, livre.top() + 5.), vec2(larguras[i], ALTURA - 5.));
            if r.right() > livre.right() + 1. {
                cabem = false;
                break;
            }
            x = r.right() + 2.;
            let chave = self.abas[i].chave;
            let (metodo, icone, nome, sujo) = &caras[i];
            let esta = chave == self.atual;
            let id = ui.id_salt_("aba", chave);
            let resp = ui.interact(r, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::Default);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Tab, true, esta, format!("Aba {nome}")));
            let sobre = resp.contains_pointer();
            let cantos = CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 };
            if esta {
                // Desce um pouco mais, para cobrir a linha da ilha e virar uma coisa só.
                let ate = Rect::from_min_max(r.min, pos2(r.right(), corpo.top() + 1.5));
                p.rect(ate, cantos, c.painel, Stroke::new(1., c.linha), egui::StrokeKind::Inside);
                p.rect_filled(Rect::from_min_max(pos2(r.left() + 1., corpo.top() - 1.), pos2(r.right() - 1., corpo.top() + 2.)), 0, c.painel);
                p.rect_filled(Rect::from_min_size(pos2(r.left() + 12., r.top()), vec2(r.width() - 24., 2.)), 1, c.destaque);
            } else if sobre {
                p.rect_filled(r.shrink2(vec2(1., 3.)), 8, com_alfa(c.texto, 0.055));
            }
            let mut livre = r.shrink2(vec2(11., 0.));
            match metodo {
                Some((m, cor)) => livre.min.x = escrever(&p, livre, m, mono_forte(10.), if esta { *cor } else { com_alfa(*cor, 0.8) }) + 7.,
                None => {
                    icones::pintar(&p, livre.with_max_x(livre.left() + 15.), *icone, 14., if esta { c.destaque } else { c.apagado });
                    livre.min.x += 22.;
                }
            }
            livre.max.x -= 18.;
            escrever(&p, livre, nome, if esta { media(13.) } else { normal(13.) }, if esta { c.texto } else { misturar(c.suave, c.texto, if sobre { 0.6 } else { 0. }) });
            let fim = Rect::from_center_size(pos2(r.right() - 15., r.center().y), vec2(18., 18.));
            let x_resp = ui.interact(fim, id.with("fechar"), Sense::click());
            x_resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, format!("Fechar {nome}")));
            if sobre || x_resp.hovered() {
                if x_resp.hovered() {
                    p.rect_filled(fim, 6, com_alfa(c.texto, 0.12));
                }
                icones::pintar(&p, fim, Icone::Fechar, 11., c.suave);
            } else if *sujo {
                p.circle_filled(fim.center(), 3.5, c.destaque);
            }
            if x_resp.clicked() || resp.clicked_by(PointerButton::Middle) {
                fechar = Some(chave);
            } else if resp.clicked() || resp.drag_started() {
                ir = Some(chave);
            }
            resp.dnd_set_drag_payload(ArrastaAba(chave));
            if let Some(v) = resp.dnd_release_payload::<ArrastaAba>() {
                let antes = ui.input(|i| i.pointer.interact_pos()).is_some_and(|m| m.x < r.center().x);
                levar = Some((v.0, if antes { i } else { i + 1 }));
            }
            if let Some(v) = resp.dnd_hover_payload::<ArrastaAba>().filter(|v| v.0 != chave) {
                let _ = v;
                let antes = ui.input(|i| i.pointer.interact_pos()).is_some_and(|m| m.x < r.center().x);
                let xx = if antes { r.left() - 1. } else { r.right() + 1. };
                p.vline(xx, r.shrink(6.).y_range(), Stroke::new(2., c.destaque));
            }
            menu_de_contexto(&resp, |m| {
                if m.com(Item::novo(Icone::Fechar, "Fechar").atalho(tecla_de(&Pedido::FecharAba))) {
                    fechar = Some(chave);
                }
                if m.com(Item::novo(None, "Fechar as outras").desligado_se((n < 2).then_some("Só há esta"))) {
                    outras = Some(chave);
                }
                if let Some(e) = self.abas[i].editor().filter(|e| !e.solto) {
                    m.separar();
                    if m.item(Icone::Lista, "Mostrar na lateral") {
                        self.vista = Vista::Requests;
                        self.lateral.mostrar = Some(e.id.clone());
                    }
                }
            });
        }
        let mais = Rect::from_min_size(pos2(x + 4., livre.top() + 7.), vec2(28., 28.));
        pecas::dentro(ui, mais, |ui| {
            if Botao::so_icone(Icone::Mais, "Novo request").leve().altura(28.).atalho(tecla_de(&Pedido::NovoRequest)).ver(ui).clicked() {
                pedido = Some(Pedido::NovoRequest);
            }
        });
        if !cabem || de > 0 {
            let r = Rect::from_min_size(pos2(tira.right() - 30., livre.top() + 7.), vec2(28., 28.));
            pecas::dentro(ui, r, |ui| {
                let b = Botao::so_icone(Icone::SetaBaixo, "Todas as abas").leve().altura(28.).ver(ui);
                menu_do_botao(&b, 260., |m| {
                    for (a, (metodo, icone, nome, _)) in self.abas.iter().zip(&caras) {
                        let i = Item::novo(*icone, nome.as_str()).marcado(a.chave == self.atual).detalhe(metodo.as_ref().map_or("", |m| m.0.as_str()));
                        if m.com(i) {
                            ir = Some(a.chave);
                        }
                    }
                });
            });
        }
        if let Some((qual, para)) = levar
            && let Some(i) = self.abas.iter().position(|a| a.chave == qual)
        {
            let a = self.abas.remove(i);
            let para = if i < para { para - 1 } else { para };
            self.abas.insert(para.min(self.abas.len()), a);
            self.guardar_logo();
        }
        if let Some(q) = ir {
            self.atual = q;
            self.lateral.mostrar = self.aba().and_then(Aba::editor).map(|e| e.id.clone());
            self.guardar_logo();
        }
        if let Some(q) = fechar {
            self.fechar_aba(q);
        }
        if let Some(q) = outras {
            self.fechar_outras(q);
        }
        if let Some(q) = pedido {
            self.pedir(q);
        }
    }

    /// No canto: qual ambiente vale, e o que cada variável vale agora. Devolve onde começa.
    fn ver_escolha_de_ambiente(&mut self, ui: &mut Ui, tira: Rect) -> f32 {
        let c = cores();
        let nome = self.arvore().ambiente().map(|e| e.nome.clone());
        let g = cortado(ui.painter(), nome.as_deref().unwrap_or("Sem ambiente"), media(13.), c.texto, 150.);
        let olho = Rect::from_min_size(pos2(tira.right() - 30., tira.top() + 3.), vec2(30., 30.));
        let largura = g.size().x + 50.;
        let caixa = Rect::from_min_size(pos2(olho.left() - 4. - largura, tira.top() + 3.), vec2(largura, 30.));
        let resp = ui.interact(caixa, ui.scope_id().with("ambiente"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ComboBox, true, format!("Ambiente {}", nome.as_deref().unwrap_or("nenhum"))));
        let cor = nome.as_deref().map_or(c.apagado, cor_do_ambiente);
        ui.painter().rect(caixa, 9, if resp.hovered() { c.elevado } else { misturar(c.fundo, c.elevado, 0.6) }, Stroke::new(1., c.linha), egui::StrokeKind::Inside);
        ui.painter().circle_filled(pos2(caixa.left() + 15., caixa.center().y), 4., cor);
        ui.painter().galley(pos2(caixa.left() + 27., caixa.center().y - g.size().y / 2.), g, c.texto);
        icones::pintar(ui.painter(), Rect::from_center_size(pos2(caixa.right() - 13., caixa.center().y), vec2(14., 14.)), Icone::SetaBaixo, 12., c.apagado);
        let mut p = None;
        menu_do_botao(&resp, 260., |m| {
            let ativo = self.arvore().ambiente().map(|e| e.id.clone());
            if m.com(Item::novo(None, "Sem ambiente").marcado(ativo.is_none())) {
                p = Some(Pedido::Ambiente(None));
            }
            for e in &self.arvore().ambientes {
                if m.com(Item::novo(None, e.nome.as_str()).marcado(ativo.as_ref() == Some(&e.id)).detalhe(base::texto::plural(e.valores.iter().filter(|v| !v.vazia()).count(), "variável", "variáveis"))) {
                    p = Some(Pedido::Ambiente(Some(e.id.clone())));
                }
            }
            m.separar();
            if let Some(id) = &ativo
                && m.item(Icone::Editar, "Editar este ambiente")
            {
                p = Some(Pedido::EditarAmbiente(id.clone()));
            }
            if m.com(Item::novo(Icone::Mais, "Novo ambiente").atalho(tecla_de(&Pedido::NovoAmbiente))) {
                p = Some(Pedido::NovoAmbiente);
            }
            if m.item(Icone::Globo, "Variáveis globais") {
                p = Some(Pedido::Globais);
            }
        });
        pecas::dentro(ui, olho, |ui| {
            let b = Botao::so_icone(Icone::Olho, "Ver as variáveis").leve().altura(30.).ativo(self.lateral.variaveis).atalho(tecla_de(&Pedido::Variaveis)).ver(ui);
            if b.clicked() {
                self.lateral.variaveis = !self.lateral.variaveis;
            }
        });
        if self.lateral.variaveis {
            self.ver_variaveis(ui, pos2(olho.right(), olho.bottom() + 6.), olho, &mut p);
        }
        if let Some(p) = p {
            self.pedir(p);
        }
        caixa.left()
    }

    /// O quadro com todas as variáveis que valem na aba atual, e de onde cada uma vem.
    fn ver_variaveis(&mut self, ui: &mut Ui, canto: egui::Pos2, botao: Rect, p: &mut Option<Pedido>) {
        let c = cores();
        let id = self.aba().map(|a| match &a.c {
            Conteudo::Request(e) => e.id.clone(),
            Conteudo::Grupo(g) => g.id.clone(),
            _ => String::new(),
        });
        let sabe = self.sabe(&id.unwrap_or_default());
        let mut busca = std::mem::take(&mut self.lateral.busca_de_variavel);
        let largura = 460.;
        let area = egui::Area::new(egui::Id::unique("variaveis")).order(egui::Order::Foreground).fixed_pos(pos2(canto.x - largura, canto.y)).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(c.flutuante).stroke(Stroke::new(1., c.linha_forte)).corner_radius(14).shadow(c.sombra_alta()).inner_margin(12).show(ui, |ui| {
                ui.set_width(largura - 24.);
                Campo::busca(&mut busca, "Procurar variável").com_foco().limpavel().ver(ui);
                ui.add_space(4.);
                let q = base::texto::sem_acento(&busca);
                let v: Vec<_> = sabe.0.iter().filter(|(k, v)| q.is_empty() || base::texto::sem_acento(k).contains(&q) || base::texto::sem_acento(&v.origem).contains(&q)).collect();
                if v.is_empty() {
                    pecas::paragrafo(ui, if busca.is_empty() { "Nenhuma variável vale aqui ainda. Crie num ambiente, na collection ou nas globais." } else { "Nenhuma com este nome." }, normal(13.), c.suave);
                }
                egui::ScrollArea::vertical().max_height(380.).min_scrolled_height(380f32.min(v.len() as f32 * 34.)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    for (nome, x) in v {
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, nome.as_str()));
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 8, c.realce);
                        }
                        let tom = if x.escopo == Escopo::Execucao { c.info } else if x.escopo == Escopo::Ambiente { c.marca } else { c.neutro };
                        let de = pecas::largura_da_etiqueta(ui.painter(), false, &x.origem, 120.);
                        pecas::pintar_etiqueta(ui.painter(), pos2(r.right() - de - 6., r.center().y), None, &x.origem, tom, 120.);
                        let livre = Rect::from_min_max(pos2(r.left() + 8., r.top()), pos2(r.right() - de - 16., r.bottom()));
                        let fim = escrever(ui.painter(), livre.with_max_x(livre.left() + livre.width() * 0.5), nome, mono_forte(12.5), c.texto);
                        escrever(ui.painter(), livre.with_min_x(fim.max(livre.left() + 130.) + 12.), &x.mostrada().replace('\n', " "), mono(12.), c.suave);
                        let resp = resp.on_hover_ui_at_pointer(|ui| escrita::explicar(ui, &sabe, nome));
                        if resp.clicked() {
                            *p = Some(match x.escopo {
                                Escopo::Globais => Pedido::Globais,
                                Escopo::Ambiente => Pedido::EditarAmbiente(x.dono.clone()),
                                Escopo::Execucao => continue,
                                _ => Pedido::Abrir(x.dono.clone()),
                            });
                        }
                    }
                });
            });
        });
        self.lateral.busca_de_variavel = busca;
        let fora = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()).is_some_and(|m| !area.response.rect.contains(m) && !botao.contains(m));
        if fora || p.is_some() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.lateral.variaveis = false;
        }
    }
}

struct ArrastaAba(u64);

/// Um id estável por coisa, em vez de por posição.
pub trait IdDe {
    fn id_salt_(&self, sal: &str, chave: u64) -> egui::Id;
}
impl IdDe for Ui {
    fn id_salt_(&self, sal: &str, chave: u64) -> egui::Id {
        egui::Id::unique((sal.to_owned(), chave))
    }
}
