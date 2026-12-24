//! O que cada pedido faz.
use super::{Conduit, Pedido, Vista, abas::Conteudo, ajustes, codigo, escrita::por_cursor, janelas};
use crate::nucleo::variaveis::GLOBAIS;
use base::{
    moldura::{ComMoldura, Sobre, Teclas},
    pecas::TomDoRecado,
    sistema,
};
use egui::{Id, ViewportCommand};

impl Conduit {
    /// Guarda um trabalho para depois do desenho, quando todas as abas estão no lugar.
    pub fn logo(&mut self, f: impl FnOnce(&mut Self) + 'static) {
        self.depois.push(Box::new(f));
        self.ctx.request_repaint();
    }

    /// Sobre o que as teclas de item agem: o escolhido na árvore, se ela tem o foco, ou a aba.
    fn alvo(&self) -> Option<String> {
        if self.vista == Vista::Requests && self.ctx.memory(|m| m.has_focus(Id::unique("arvore"))) {
            return self.lateral.escolhido.clone();
        }
        self.aba().and_then(|a| match &a.c {
            Conteudo::Request(e) => Some(e.id.clone()),
            Conteudo::Grupo(g) => Some(g.id.clone()),
            Conteudo::Ambiente(e) => Some(e.id.clone()),
            _ => None,
        })
    }

    pub fn atender(&mut self, p: Pedido) {
        // A aba à vista está fora da lista enquanto é desenhada, então o pedido espera a vez dela.
        if self.atual != 0 && !self.abas.iter().any(|a| a.chave == self.atual) {
            self.logo(move |a| a.atender(p));
            return;
        }
        let chave = self.atual;
        if self.ws.is_none() && !matches!(p, Pedido::Workspaces | Pedido::NovoWorkspace | Pedido::Workspace(_) | Pedido::Ajustes | Pedido::Teclas | Pedido::Sobre | Pedido::Zoom(_) | Pedido::TelaCheia | Pedido::Sair) {
            return;
        }
        match p {
            Pedido::Paleta => self.moldura.paleta.abrir(),
            Pedido::IrPara => {
                self.so_requests = true;
                self.moldura.paleta.abrir();
            }
            Pedido::Enviar => match self.aba().map(|a| &a.c) {
                Some(Conteudo::Request(_)) => self.enviar(chave, false),
                Some(Conteudo::Rodar(_)) => self.comecar_a_rodar(chave),
                _ => {}
            },
            Pedido::Parar => {
                if let Some(a) = self.aba_mut().filter(|a| !matches!(a.c, Conteudo::Arquivos(_))) {
                    a.parar();
                }
            }
            Pedido::Salvar => {
                let tem = self.editor_atual().is_some_and(|e| e.sujo);
                if tem {
                    self.salvar(chave);
                }
            }
            Pedido::SalvarTudo => {
                let v: Vec<u64> = self.abas.iter().filter(|a| a.editor().is_some_and(|e| e.sujo && !e.solto)).map(|a| a.chave).collect();
                let n = v.len();
                v.into_iter().for_each(|c| self.salvar(c));
                if n > 0 {
                    self.dizer(TomDoRecado::Certo, format!("{} salvos.", super::editor::quantos_requests(n)).replace("1 request salvos", "1 request salvo"));
                }
            }
            Pedido::Url => {
                if let Some(e) = self.editor_atual() {
                    e.focar_url = true;
                }
            }
            Pedido::Codigo => codigo::abrir(self),
            Pedido::CopiarCurl => {
                if let Some(id) = self.alvo() {
                    self.copiar_curl(&id);
                }
            }
            Pedido::Localizar => match self.aba_mut().map(|a| &mut a.c) {
                Some(Conteudo::Request(e)) if e.quadro.chegou.is_some() => e.quadro.localizar(),
                Some(Conteudo::Envio(e)) => e.quadro.localizar(),
                _ => match self.vista {
                    Vista::Historico => por_cursor(&self.ctx, Id::unique("busca do histórico"), self.historico.busca.chars().count()),
                    _ => self.focar_busca(),
                },
            },
            Pedido::Proximo => match self.aba_mut().map(|a| &mut a.c) {
                Some(Conteudo::Request(e)) => e.quadro.proximo(1),
                Some(Conteudo::Envio(e)) => e.quadro.proximo(1),
                _ => {}
            },
            Pedido::Variaveis => self.lateral.variaveis = !self.lateral.variaveis,
            Pedido::Vista(v) => {
                self.ajustes.lateral_aberta = true;
                self.vista = v;
                self.guardar_logo();
            }
            Pedido::Importar => janelas::abrir_importar(self),
            Pedido::ColarCurl => janelas::abrir_colar(self),
            Pedido::Exportar => self.abrir_exportar(None),
            Pedido::NovoRequest => self.novo_request(),
            Pedido::NovaCollection => self.nova_collection(),
            Pedido::NovaPasta => self.nova_pasta(None),
            Pedido::NovoAmbiente => self.novo_ambiente(),
            Pedido::NovoServidor => self.editar_servidor(None),
            Pedido::Duplicar => match self.aba().map(|a| &a.c) {
                Some(Conteudo::Request(e)) if e.solto => {
                    let (n, r) = (e.nome.clone(), e.request.clone());
                    self.abrir_solto(&n, r);
                }
                Some(Conteudo::Ambiente(e)) => {
                    let id = e.id.clone();
                    self.duplicar_ambiente(&id);
                }
                _ => {
                    if let Some(id) = self.alvo() {
                        self.duplicar(&id);
                    }
                }
            },
            Pedido::Renomear => {
                if let Some(id) = self.alvo().filter(|i| i != GLOBAIS) {
                    self.renomear(&id);
                }
            }
            Pedido::Excluir => {
                if let Some(id) = self.alvo() {
                    if self.arvore().ambientes.iter().any(|a| a.id == id) { self.excluir_ambiente(&id) } else { self.excluir(&id) }
                }
            }
            Pedido::Favorito => {
                if let Some(id) = self.alvo() {
                    self.favoritar(&id);
                }
            }
            Pedido::Rodar => match self.lugar_atual().or_else(|| self.arvore().collections.first().map(|c| c.id.clone())) {
                Some(id) => self.abrir_rodar(&id),
                None => self.dizer(TomDoRecado::Aviso, "Não há nenhuma collection para rodar."),
            },
            Pedido::FecharAba => self.fechar_aba(chave),
            Pedido::FecharOutras => self.fechar_outras(chave),
            Pedido::Reabrir => {
                while let Some(id) = self.fechadas.pop() {
                    if self.no(&id).is_some() {
                        self.abrir_request(&id);
                        break;
                    }
                }
            }
            Pedido::AbaAoLado(n) => self.aba_ao_lado(n),
            Pedido::AbaN(n) => {
                // O 9 vai sempre para a última, como nos navegadores.
                if let Some(a) = if n == 8 { self.abas.last() } else { self.abas.get(n) } {
                    self.atual = a.chave;
                    self.guardar_logo();
                }
            }
            Pedido::Lateral => self.ajustes.lateral_aberta = !self.ajustes.lateral_aberta,
            Pedido::Console => self.console.aberto = !self.console.aberto,
            Pedido::EmPe => self.ajustes.em_pe = !self.ajustes.em_pe,
            Pedido::Cookies => janelas::abrir_cookies(self),
            Pedido::Certificados => janelas::abrir_certificados(self),
            Pedido::Globais => self.abrir_ambiente(GLOBAIS),
            Pedido::Workspaces => janelas::abrir_workspaces(self),
            Pedido::NovoWorkspace => janelas::novo_workspace(self),
            Pedido::PastaDoWorkspace => {
                if let Some(w) = &self.ws {
                    sistema::abrir_caminho(&w.w.pasta);
                }
            }
            Pedido::Ajustes => ajustes::abrir(self),
            Pedido::Teclas => self.mostrar(Teclas(&[])),
            Pedido::Sobre => {
                let mut linhas = vec![("Versão".to_owned(), env!("CARGO_PKG_VERSION").to_owned()), ("Workspaces em".into(), sistema::curto(&self.raiz))];
                if let Some(w) = &self.ws {
                    linhas.push(("Este workspace".into(), format!("{}, {}", w.w.nome, super::editor::quantos_requests(w.arvore.total()))));
                }
                self.mostrar(Sobre { frase: "Testa e conversa com APIs, com tudo em arquivos de texto que cabem no Git e os segredos num cofre à parte.".into(), linhas });
            }
            Pedido::Zoom(n) => self.ajustes.zoom = if n == 0 { 0 } else { (self.ajustes.zoom + n).clamp(-4, 8) },
            Pedido::TelaCheia => {
                let cheia = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!cheia));
            }
            Pedido::Sair => self.ctx.send_viewport_cmd(ViewportCommand::Close),
            Pedido::Abrir(id) => {
                if self.no(&id).is_some_and(|n| n.e_request()) { self.abrir_request(&id) } else { self.abrir_grupo(&id) }
            }
            Pedido::Ambiente(id) => {
                let nome = id.as_ref().and_then(|i| self.arvore().ambientes.iter().find(|a| a.id == *i)).map(|a| a.nome.clone());
                self.mudar(|a| a.ativo = id);
                self.dizer(TomDoRecado::Info, nome.map_or("Nenhum ambiente em uso.".into(), |n| format!("Usando o ambiente {n}.")));
            }
            Pedido::EditarAmbiente(id) => self.abrir_ambiente(&id),
            Pedido::Workspace(id) => self.abrir_workspace(&id),
            Pedido::Servidor(id) => self.abrir_servidor(&id, true, None),
        }
    }
}
