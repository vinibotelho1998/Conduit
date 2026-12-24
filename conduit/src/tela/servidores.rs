//! Os servidores SFTP guardados: a lista na lateral e a ficha de cada um.
use super::{
    Conduit, Pedido,
    abas::Conteudo,
    editor::chave_com_texto,
    escrita::rotulo,
    tabela::{arquivo_que_veio, pedir_arquivo},
};
use crate::nucleo::{
    modelo::novo_id,
    sftp::{Entrar, Perfil},
};
use base::{
    cor::com_alfa,
    icones::{self, Icone},
    moldura::{ComMoldura, Dialogo, Pergunta},
    pecas::{self, Botao, Campo, Corte, Item, Janela, TomDoRecado, escrever, menu_de_contexto, rodape, vazio},
    tema::{cores, media, mono, normal},
};
use egui::{Align, Context, CursorIcon, Id, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

struct Ficha {
    perfil: Perfil,
    porta: String,
    senha: String,
    frase: String,
    novo: bool,
    tentou: bool,
}

impl Dialogo<Conduit> for Ficha {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let (mut salvar, mut abrir) = (false, false);
        self.perfil.porta = self.porta.trim().parse().unwrap_or(0);
        let problema = self.perfil.problema();
        let (fechar, cancelou) = Janela::nova("servidor", if self.novo { "Novo servidor" } else { "Servidor" }).icone(Icone::Disco, c.marca).largura(500.).firme().ver(ctx, |ui| {
            let p = &mut self.perfil;
            ui.spacing_mut().item_spacing.y = 4.;
            rotulo(ui, "Nome");
            Campo::novo(&mut p.nome, "Como quer chamar").ver(ui);
            ui.horizontal(|ui| {
                let l = ui.available_width();
                ui.vertical(|ui| {
                    rotulo(ui, "Endereço");
                    if Campo::novo(&mut p.host, "servidor.com.br").mono().largura(l - 110.).com_foco().ver(ui).changed()
                        && let Some((u, h)) = p.host.clone().split_once('@')
                    {
                        // Colar `usuario@servidor` preenche os dois.
                        (p.usuario, p.host) = (u.into(), h.into());
                    }
                });
                ui.vertical(|ui| {
                    rotulo(ui, "Porta");
                    Campo::novo(&mut self.porta, "22").mono().largura(100.).ver(ui);
                });
            });
            rotulo(ui, "Usuário");
            Campo::novo(&mut p.usuario, "").mono().ver(ui);
            rotulo(ui, "Como entrar");
            pecas::abas(ui, "entrar", &mut p.entrar, &Entrar::TODOS.map(|e| pecas::Aba::nova(e, e.nome())), false);
            match p.entrar {
                Entrar::Senha => {
                    rotulo(ui, "Senha");
                    Campo::novo(&mut self.senha, "vazia pergunta ao conectar").senha(true).ver(ui);
                    pecas::paragrafo(ui, "Fica no cofre deste computador, nunca nos arquivos do workspace.", normal(12.), c.apagado);
                }
                Entrar::Chave => {
                    let id = Id::unique("chave do servidor");
                    if let Some(a) = arquivo_que_veio(ui, id) {
                        p.chave = a;
                    }
                    rotulo(ui, "Arquivo da chave privada");
                    ui.horizontal(|ui| {
                        let l = ui.available_width();
                        Campo::novo(&mut p.chave, "~/.ssh/id_ed25519").mono().largura(l - 96.).ver(ui);
                        if Botao::novo("Escolher").ver(ui).clicked() {
                            pedir_arquivo(ui, id);
                        }
                    });
                    rotulo(ui, "Frase da chave");
                    Campo::novo(&mut self.frase, "só se a chave tiver uma").senha(true).ver(ui);
                }
                Entrar::Agente => drop(pecas::paragrafo(ui, "Usa as chaves que o ssh deste computador já conhece, do agente e da pasta .ssh.", normal(12.5), c.suave)),
            }
            rotulo(ui, "Pasta em que abrir");
            Campo::novo(&mut p.raiz, "a do usuário").mono().ver(ui);
            ui.add_space(6.);
            chave_com_texto(ui, &mut p.antigo, "Aceitar segurança antiga", "Só para equipamento velho, que não fala os algoritmos de hoje.");
            if let Some(m) = problema.as_ref().filter(|_| self.tentou) {
                pecas::faixa(ui, c.ruim, Icone::Alerta, m, |_| {});
            }
            rodape(ui, |ui| {
                abrir = Botao::novo("Salvar e abrir").principal().ver(ui).clicked();
                salvar = Botao::novo("Salvar").ver(ui).clicked();
                Botao::novo("Cancelar").leve().ver(ui).clicked()
            })
        });
        if salvar || abrir {
            self.tentou = true;
            if problema.is_none() {
                app.guardar_servidor(self);
                if abrir {
                    app.abrir_servidor(&self.perfil.id, true, None);
                }
                return false;
            }
        }
        !(fechar || cancelou)
    }
}

impl Conduit {
    pub fn perfil(&self, id: &str) -> Option<Perfil> {
        self.arvore().servidores.iter().map(Perfil::ler).find(|p| p.id == id)
    }

    pub fn editar_servidor(&mut self, id: Option<&str>) {
        let perfil = id.and_then(|i| self.perfil(i));
        let novo = perfil.is_none();
        let perfil = perfil.unwrap_or_default();
        let guardados = self.ws.as_ref().and_then(|w| w.cofre(&self.conta).ler().ok()).unwrap_or_default();
        let g = |o: &str| guardados.get(&perfil.no_cofre(o)).cloned().unwrap_or_default();
        self.mostrar(Ficha { senha: g("senha"), frase: g("frase"), porta: perfil.porta.to_string(), perfil, novo, tentou: false });
    }

    fn guardar_servidor(&mut self, f: &mut Ficha) {
        let p = &mut f.perfil;
        p.host = p.host.trim().into();
        p.usuario = p.usuario.trim().into();
        if p.nome.trim().is_empty() {
            p.nome = p.host.clone();
        }
        let (m, id) = (p.escrever(), p.id.clone());
        self.mudar(|a| match a.servidores.iter_mut().find(|s| Perfil::ler(s).id == id) {
            Some(s) => *s = m,
            None => a.servidores.push(m),
        });
        let segredos = [(p.no_cofre("senha"), f.senha.clone()), (p.no_cofre("frase"), f.frase.clone())];
        self.guardar_no_cofre(segredos.into());
        for a in &mut self.abas {
            if let Conteudo::Arquivos(t) = &mut a.c
                && t.perfil.id == id
            {
                t.perfil = p.clone();
            }
        }
    }

    /// Um valor vazio tira do cofre.
    pub fn guardar_no_cofre(&mut self, v: Vec<(String, String)>) {
        let Some(w) = &self.ws else { return };
        let r = w.cofre(&self.conta).mudar(|c| {
            for (k, v) in v {
                if v.is_empty() { drop(c.remove(&k)) } else { drop(c.insert(k, v)) }
            }
        });
        if let Err(e) = r {
            self.dizer_erro("O cofre não aceitou", &format!("{e:#}"));
        }
    }

    pub fn ver_servidores(&mut self, ui: &mut Ui, onde: Rect) {
        let c = cores();
        let mut corte = Corte(onde);
        pecas::em_fila(ui, corte.topo(34., 6.), |ui| {
            if Botao::novo("Novo servidor").icone(Icone::Mais).cheio().ver(ui).clicked() {
                self.editar_servidor(None);
            }
        });
        let perfis: Vec<Perfil> = self.arvore().servidores.iter().map(Perfil::ler).collect();
        if perfis.is_empty() {
            pecas::dentro(ui, corte.0, |ui| vazio(ui, Icone::Disco, "Nenhum servidor", "Guarde aqui os servidores que você acessa por SFTP, para ver, baixar e enviar arquivos.", |_| {}));
            return;
        }
        let ligados: Vec<String> = self.abas.iter().filter_map(|a| if let Conteudo::Arquivos(t) = &a.c { t.ligado().then(|| t.perfil.id.clone()) } else { None }).collect();
        let mut fazer: Option<Box<dyn FnOnce(&mut Self)>> = None;
        let mut u = ui.new_child(UiBuilder::new().max_rect(corte.0).layout(Layout::top_down(Align::Min)));
        pecas::linhas(&mut u, "servidores", 48., perfis.len(), None, |ui, i, r| {
            let s = &perfis[i];
            let resp = ui.interact(r, Id::unique(("servidor", &s.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ListItem, true, s.nome.as_str()));
            if resp.hovered() {
                ui.painter().rect_filled(r.shrink2(vec2(0., 1.)), 9, com_alfa(c.texto, 0.05));
            }
            let q = Rect::from_center_size(pos2(r.left() + 22., r.center().y), vec2(30., 30.));
            ui.painter().rect_filled(q, 9, c.realce);
            icones::pintar(ui.painter(), q, Icone::Disco, 16., c.suave);
            if ligados.contains(&s.id) {
                ui.painter().circle(q.right_bottom() - vec2(3., 3.), 4.5, c.bom.cor, egui::Stroke::new(2., c.fundo));
            }
            let x = Rect::from_min_max(pos2(r.left() + 46., r.top() + 6.), pos2(r.right() - 8., r.top() + 25.));
            escrever(ui.painter(), x, &s.nome, media(13.5), c.texto);
            escrever(ui.painter(), x.translate(vec2(0., 18.)), &s.rotulo(), mono(11.5), c.apagado);
            let id = s.id.clone();
            if resp.clicked() {
                let id = id.clone();
                fazer = Some(Box::new(move |a| a.pedir(Pedido::Servidor(id))));
            }
            menu_de_contexto(&resp, |m| {
                if m.item(Icone::Elo, "Abrir em outra aba") {
                    let id = id.clone();
                    fazer = Some(Box::new(move |a| a.abrir_servidor(&id, false, None)));
                }
                if m.item(Icone::Editar, "Editar") {
                    let id = id.clone();
                    fazer = Some(Box::new(move |a| a.editar_servidor(Some(&id))));
                }
                if m.item(Icone::Copiar, "Duplicar") {
                    let mut n = s.clone();
                    fazer = Some(Box::new(move |a| {
                        n.id = novo_id("sftp");
                        n.nome = format!("{} cópia", n.nome);
                        a.mudar(|t| t.servidores.push(n.escrever()));
                    }));
                }
                m.separar();
                if m.com(Item::novo(Icone::Lixeira, "Excluir").perigo()) {
                    let s = s.clone();
                    fazer = Some(Box::new(move |a| {
                        a.mostrar(Pergunta::nova(format!("Excluir {}", s.nome), "O endereço e a senha guardada saem deste workspace. Nada muda no servidor.", "Excluir").perigo().sim(move |a: &mut Self, _| {
                            a.mudar(|t| t.servidores.retain(|x| Perfil::ler(x).id != s.id));
                            a.guardar_no_cofre(vec![(s.no_cofre("senha"), String::new()), (s.no_cofre("frase"), String::new())]);
                            a.dizer(TomDoRecado::Info, format!("{} foi excluído.", s.nome));
                        }));
                    }));
                }
            });
        });
        if let Some(f) = fazer {
            f(self);
        }
    }
}
