//! As variáveis de um ambiente, ou as globais. Gravam sozinhas.
use super::{
    Conduit,
    abas::cor_do_ambiente,
    tabela::{Tabela, cabeca},
};
use crate::nucleo::{
    modelo::{Linha, novo_id},
    variaveis::GLOBAIS,
};
use base::{
    icones::{self, Icone},
    pecas::{self, Botao, Corte, Item, escrever, menu_do_botao},
    tema::{cores, forte, normal},
};
use egui::{Id, Rect, Stroke, Ui, pos2, vec2};

pub struct Tela {
    pub id: String,
}

impl Tela {
    pub fn nova(id: &str) -> Self {
        Self { id: id.into() }
    }
}

/// Nomes que quase sempre são segredo, para avisar quem deixou à mostra.
fn parece_segredo(l: &Linha) -> bool {
    let n = l.chave.to_lowercase();
    !l.secreta && !l.valor.trim().is_empty() && !l.valor.contains("{{") && ["senha", "password", "secret", "token", "api_key", "apikey", "api-key", "chave_api", "private"].iter().any(|p| n.contains(p)) && !n.contains("url") && !n.contains("endpoint")
}

impl Conduit {
    pub fn duplicar_ambiente(&mut self, id: &str) {
        let Some(e) = self.arvore().ambientes.iter().find(|e| e.id == id) else { return };
        let mut n = e.clone();
        n.id = novo_id("env");
        n.nome = format!("{} cópia", n.nome);
        let novo = n.id.clone();
        self.mudar(|a| a.ambientes.push(n));
        self.logo(move |a| a.abrir_ambiente(&novo));
    }

    pub fn ver_ambiente(&mut self, ui: &mut Ui, onde: Rect, t: &mut Tela) {
        let c = cores();
        let globais = t.id == GLOBAIS;
        let a = self.arvore();
        let (nome, mut linhas) = if globais { ("Variáveis globais".to_owned(), a.globais.clone()) } else { a.ambientes.iter().find(|e| e.id == t.id).map(|e| (e.nome.clone(), e.valores.clone())).unwrap_or_default() };
        let em_uso = a.ativo.as_ref() == Some(&t.id);
        let mut corte = Corte(onde);
        let topo = corte.topo(66., 0.).shrink2(vec2(16., 0.));
        pecas::do_fim(ui, topo, |ui| {
            if !globais {
                let b = Botao::so_icone(Icone::OpcoesEmPe, "Mais do ambiente").leve().ver(ui);
                menu_do_botao(&b, 220., |m| {
                    if m.com(Item::novo(Icone::Editar, "Renomear").atalho("F2")) {
                        self.renomear(&t.id);
                    }
                    if m.item(Icone::Copiar, "Duplicar") {
                        self.duplicar_ambiente(&t.id);
                    }
                    m.separar();
                    if m.com(Item::novo(Icone::Lixeira, "Excluir").perigo()) {
                        self.excluir_ambiente(&t.id);
                    }
                });
                if em_uso {
                    pecas::etiqueta(ui, "Em uso", c.bom);
                } else if Botao::novo("Usar este").icone(Icone::Certo).ver(ui).clicked() {
                    let id = t.id.clone();
                    self.mudar(|a| a.ativo = Some(id));
                }
            }
            let r = ui.available_rect_before_wrap();
            let q = Rect::from_min_size(pos2(r.left(), r.center().y - 17.), vec2(34., 34.));
            ui.painter().rect_filled(q, 11, if globais { c.marca.fundo } else { base::cor::com_alfa(cor_do_ambiente(&nome), 0.16) });
            icones::pintar(ui.painter(), q, Icone::Globo, 18., if globais { c.marca.texto } else { cor_do_ambiente(&nome) });
            let x = Rect::from_min_max(pos2(q.right() + 12., r.center().y - 19.), pos2(r.right() - 8., r.center().y + 1.));
            escrever(ui.painter(), x, &nome, forte(16.), c.texto);
            escrever(ui.painter(), x.translate(vec2(0., 20.)), if globais { "Valem em todo o workspace. Qualquer outra com o mesmo nome ganha destas." } else { "Ganham das globais, das collections e das pastas enquanto este ambiente estiver em uso." }, normal(12.5), c.suave);
        });
        ui.painter().hline(corte.0.x_range(), corte.0.top(), Stroke::new(1., c.linha));
        let id = Id::unique(("ambiente", &t.id));
        cabeca(ui, corte.topo(34., 0.), "O cadeado guarda o valor no cofre deste computador, fora dos arquivos", id, &linhas);
        // Os valores daqui podem usar as globais e as dinâmicas.
        let sabe = self.sabe("");
        let aviso = |l: &Linha| parece_segredo(l).then(|| "Parece um segredo, e está em texto puro no arquivo. Aperte o cadeado para guardar no cofre.".to_owned());
        if (Tabela { segredo: true, aviso: &aviso, ..Tabela::nova("nome", "valor", &sabe) }).ver(ui, id, corte.0, &mut linhas) {
            let id = t.id.clone();
            self.mudar(|a| {
                if globais {
                    a.globais = linhas;
                } else if let Some(e) = a.ambientes.iter_mut().find(|e| e.id == id) {
                    e.valores = linhas;
                }
            });
        }
    }
}
