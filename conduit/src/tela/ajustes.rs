//! Os ajustes do app.
use super::{Conduit, editor::chave_com_texto, escrita::rotulo};
use base::{
    icones::Icone,
    moldura::{ComMoldura, Dialogo},
    pecas::{self, Aba, Botao, Campo, Janela, rodape},
    tema::{Escolha, cores, normal},
};
use egui::Context;

struct Tela {
    proxy: Proxy,
}

#[derive(Clone, Copy, PartialEq)]
enum Proxy {
    Sistema,
    Nenhum,
    Fixo,
}

pub fn abrir(app: &mut Conduit) {
    let proxy = match app.ajustes.proxy.as_str() {
        "" => Proxy::Sistema,
        "-" => Proxy::Nenhum,
        _ => Proxy::Fixo,
    };
    app.mostrar(Tela { proxy });
}

impl Dialogo<Conduit> for Tela {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let c = cores();
        let a = &mut app.ajustes;
        let alto = (ctx.content_rect().height() - 190.).clamp(200., 560.);
        let (fechar, saiu) = Janela::nova("ajustes", "Ajustes").icone(Icone::Ajustes, c.marca).largura(560.).ver(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(alto).min_scrolled_height(alto).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.;
                rotulo(ui, "Cores");
                pecas::abas(ui, "tema", &mut a.tema, &[Aba::nova(Escolha::Sistema, "Do sistema").icone(Icone::Computador), Aba::nova(Escolha::Claro, "Claro").icone(Icone::Sol), Aba::nova(Escolha::Escuro, "Escuro").icone(Icone::Lua)], true);
                rotulo(ui, "Resposta");
                pecas::abas(ui, "posicao", &mut a.em_pe, &[Aba::nova(false, "Ao lado").icone(Icone::Colunas), Aba::nova(true, "Embaixo").icone(Icone::Linhas)], true);
                ui.add_space(10.);
                chave_com_texto(ui, &mut a.salvar_sozinho, "Salvar ao enviar", "O request que já está numa collection é salvo antes de cada envio.");
                chave_com_texto(ui, &mut a.enviar_sem_valor, "Enviar mesmo com variável sem valor", "Desligado, o envio para e mostra quais faltam.");
                chave_com_texto(ui, &mut a.avisar, "Avisar quando um envio demorado terminar", "Só quando a janela não estiver à vista.");
                chave_com_texto(ui, &mut a.quebrar, "Quebrar linhas compridas", "Nos corpos e nas respostas em texto.");
                rotulo(ui, "Proxy");
                if pecas::abas(ui, "proxy", &mut self.proxy, &[Aba::nova(Proxy::Sistema, "Do sistema"), Aba::nova(Proxy::Nenhum, "Nenhum"), Aba::nova(Proxy::Fixo, "Este")], true) {
                    a.proxy = match self.proxy {
                        Proxy::Sistema => String::new(),
                        Proxy::Nenhum => "-".into(),
                        Proxy::Fixo => "http://127.0.0.1:8080".into(),
                    };
                }
                if self.proxy == Proxy::Fixo {
                    Campo::novo(&mut a.proxy, "http://servidor:porta ou socks5://servidor:porta").mono().ver(ui);
                }
                pecas::paragrafo(ui, "O tempo limite, os redirecionamentos e a conferência do certificado ficam nos Ajustes de cada request.", normal(12.5), c.apagado);
                ui.add_space(4.);
            });
            rodape(ui, |ui| Botao::novo("Fechar").ver(ui).clicked())
        });
        if self.proxy == Proxy::Fixo && matches!(app.ajustes.proxy.trim(), "" | "-") && (fechar || saiu) {
            app.ajustes.proxy.clear();
        }
        !(fechar || saiu)
    }
}
