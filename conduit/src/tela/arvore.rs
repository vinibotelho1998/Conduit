//! O que muda na árvore: criar, salvar, renomear, duplicar, mover e excluir com volta.
use super::{Conduit, abas::Conteudo, editor::Editor, lateral::Lugar};
use crate::nucleo::{
    modelo::{Ambiente, Arvore, No, Request},
    variaveis::GLOBAIS,
};
use base::{
    icones::Icone,
    moldura::{ComMoldura, Dialogo, Pedir, Pergunta, entrou},
    pecas::{self, Botao, Campo, Janela, TomDoRecado, escrever, rodape},
    tema::{cores, media, normal},
};
use egui::{Context, CursorIcon, Sense, vec2};

/// Todos os grupos, com o nível de cada um. O que está dentro de `fora` não entra.
fn grupos(a: &Arvore, fora: Option<&str>) -> Vec<(String, String, usize)> {
    fn ir(v: &[No], nivel: usize, fora: Option<&str>, s: &mut Vec<(String, String, usize)>) {
        for n in v.iter().filter(|n| !n.e_request() && Some(n.id.as_str()) != fora) {
            s.push((n.id.clone(), n.nome.clone(), nivel));
            ir(n.itens(), nivel + 1, fora, s);
        }
    }
    let mut s = Vec::new();
    ir(&a.collections, 0, fora, &mut s);
    s
}

type AoEscolher = Box<dyn FnOnce(&mut Conduit, Option<String>, String)>;

/// Escolher a pasta de um request, com nome opcional.
struct Lugares {
    titulo: String,
    botao: &'static str,
    nome: Option<String>,
    lista: Vec<(String, String, usize)>,
    escolhido: Option<String>,
    /// Uma pasta também pode ir para a raiz.
    raiz: bool,
    busca: String,
    pronto: Option<AoEscolher>,
}

impl Dialogo<Conduit> for Lugares {
    fn ver(&mut self, app: &mut Conduit, ctx: &Context) -> bool {
        let mut feito = false;
        let (fechar, cancelou) = Janela::nova("lugares", self.titulo.as_str()).icone(Icone::Pasta, cores().marca).largura(460.).ver(ctx, |ui| {
            let c = cores();
            let mut enter = false;
            if let Some(n) = &mut self.nome {
                super::escrita::rotulo(ui, "Nome");
                let r = Campo::novo(n, "Nome do request").com_foco().ver(ui);
                enter |= r.lost_focus() && entrou(ui);
                ui.add_space(6.);
            }
            super::escrita::rotulo(ui, "Onde");
            if self.lista.len() > 12 {
                Campo::busca(&mut self.busca, "Procurar pasta").limpavel().ver(ui);
            }
            let q = base::texto::sem_acento(&self.busca);
            egui::ScrollArea::vertical().max_height(300.).min_scrolled_height(300.).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                let raiz = self.raiz.then(|| (String::new(), "Como uma collection".to_owned(), 0));
                for (id, nome, nivel) in raiz.iter().chain(self.lista.iter().filter(|(_, n, _)| q.is_empty() || base::texto::sem_acento(n).contains(&q))) {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let esta = self.escolhido.as_deref().unwrap_or_default() == id && (self.escolhido.is_some() || self.raiz);
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::ListItem, true, esta, nome.as_str()));
                    if esta || resp.hovered() {
                        ui.painter().rect_filled(r, 8, if esta { c.escolhido } else { c.realce });
                    }
                    let x = r.left() + 8. + if q.is_empty() { *nivel as f32 * 16. } else { 0. };
                    let icone = if *nivel == 0 { Icone::Cubo } else { Icone::Pasta };
                    base::icones::pintar(ui.painter(), egui::Rect::from_min_size(egui::pos2(x, r.top()), vec2(16., 30.)), icone, 14., if esta { c.destaque } else { c.suave });
                    escrever(ui.painter(), r.with_min_x(x + 23.), nome, if *nivel == 0 { media(13.5) } else { normal(13.5) }, c.texto);
                    if resp.clicked() {
                        self.escolhido = if id.is_empty() { None } else { Some(id.clone()) };
                    }
                    if resp.double_clicked() {
                        enter = true;
                    }
                }
                if self.lista.is_empty() && !self.raiz {
                    pecas::paragrafo(ui, "Ainda não há nenhuma collection. Crio uma chamada Meus requests.", normal(13.), c.suave);
                }
            });
            rodape(ui, |ui| {
                let falta = self.nome.as_ref().is_some_and(|n| n.trim().is_empty()).then_some("Falta o nome");
                feito |= (Botao::novo(self.botao).principal().desligado_se(falta).ver(ui).clicked() || enter) && falta.is_none();
                Botao::novo("Cancelar").leve().ver(ui).clicked()
            })
        });
        if feito && let Some(f) = self.pronto.take() {
            f(app, self.escolhido.take(), self.nome.take().unwrap_or_default().trim().to_owned());
        }
        !(feito || fechar || cancelou)
    }
}

impl Conduit {
    /// Guarda o request da aba. Um solto pergunta antes para onde vai.
    pub fn salvar(&mut self, chave: u64) {
        let Some(e) = self.editor_de(chave) else { return };
        if e.solto {
            self.pedir_onde_salvar(chave);
            return;
        }
        if !e.sujo {
            return;
        }
        // A lista vazia do fim e as linhas em branco não vão para o arquivo.
        for v in [&mut e.request.params, &mut e.request.headers, &mut e.request.corpo.partes] {
            v.retain(|l| !l.vazia());
        }
        e.request.regras.retain(|r| !r.onde.trim().is_empty() || !r.alvo.trim().is_empty());
        let (id, r) = (e.id.clone(), e.request.clone());
        e.salvou();
        self.mudar(|a| { let _ = a.no_mut(&id).and_then(No::request_mut).map(|x| *x = r); });
        self.lateral.mudou = true;
        self.guardar_logo();
    }

    fn pedir_onde_salvar(&mut self, chave: u64) {
        let Some(e) = self.editor_de(chave) else { return };
        let nome = if e.nome == "Novo request" { nome_pela_url(&e.request).unwrap_or(e.nome.clone()) } else { e.nome.clone() };
        let lista = grupos(self.arvore(), None);
        let escolhido = self.lugar_atual().or_else(|| lista.first().map(|l| l.0.clone()));
        self.mostrar(Lugares {
            titulo: "Salvar o request".into(),
            botao: "Salvar",
            nome: Some(nome),
            lista,
            escolhido,
            raiz: false,
            busca: String::new(),
            pronto: Some(Box::new(move |a, pai, nome| {
                let Some(r) = a.editor_de(chave).map(|e| e.request.clone()) else { return };
                let no = No::request(nome.clone(), r);
                let id = no.id.clone();
                a.mudar(|t| {
                    let pai = pai.unwrap_or_else(|| {
                        let c = No::collection("Meus requests", vec![]);
                        let id = c.id.clone();
                        t.collections.push(c);
                        id
                    });
                    if let Some(g) = t.no_mut(&pai).and_then(No::grupo_mut) {
                        g.aberto = true;
                    }
                    t.por(no, Some(&pai), usize::MAX);
                });
                if let Some(e) = a.editor_de(chave) {
                    (e.id, e.nome) = (id.clone(), nome);
                    e.salvou();
                }
                a.lateral.mostrar = Some(id);
                a.guardar_logo();
            })),
        });
    }

    /// Onde algo novo entraria: no grupo escolhido na lateral, ou ao lado do que está aberto.
    pub fn lugar_atual(&self) -> Option<String> {
        let grupo = |id: &str| -> Option<String> {
            let n = self.no(id)?;
            if n.e_request() { self.arvore().linhagem(id).last().map(|p| p.id.clone()) } else { Some(n.id.clone()) }
        };
        let da_aba = self.aba().and_then(|a| match &a.c {
            Conteudo::Request(e) => grupo(&e.id),
            Conteudo::Grupo(g) => grupo(&g.id),
            _ => None,
        });
        da_aba.or_else(|| self.lateral.escolhido.as_deref().and_then(grupo))
    }

    pub fn novo_request(&mut self) {
        let c = self.abrir_solto("Novo request", Request::novo("GET", ""));
        if let Some(e) = self.editor_de(c) {
            e.focar_url = true;
        }
    }

    /// Direto dentro de uma pasta, já salvo.
    pub fn novo_request_em(&mut self, pai: &str) {
        let no = No::request("Novo request", Request::novo("GET", ""));
        let (id, pai) = (no.id.clone(), pai.to_owned());
        self.mudar(|a| {
            if let Some(g) = a.no_mut(&pai).and_then(No::grupo_mut) {
                g.aberto = true;
            }
            a.por(no, Some(&pai), usize::MAX)
        });
        self.logo(move |a| {
            a.abrir_request(&id);
            if let Some(e) = a.editor_atual() {
                e.focar_url = true;
            }
        });
    }

    pub fn nova_collection(&mut self) {
        self.mostrar(Pedir::novo("Nova collection", "Nome", "Criar").icone(Icone::Cubo).pronto(|a: &mut Self, t, _| {
            let mut n = No::collection(t.trim(), vec![]);
            if let Some(g) = n.grupo_mut() {
                g.aberto = true;
            }
            let id = n.id.clone();
            a.mudar(|x| x.collections.push(n));
            a.lateral.mostrar = Some(id);
        }));
    }

    pub fn nova_pasta(&mut self, pai: Option<String>) {
        let Some(pai) = pai.or_else(|| self.lugar_atual()).or_else(|| self.arvore().collections.first().map(|c| c.id.clone())) else {
            self.nova_collection();
            return;
        };
        let onde = self.arvore().caminho(&pai);
        self.mostrar(Pedir::novo("Nova pasta", "Nome", "Criar").icone(Icone::PastaMais).texto(format!("Dentro de {onde}.")).pronto(move |a: &mut Self, t, _| {
            let mut n = No::pasta(t.trim(), vec![]);
            if let Some(g) = n.grupo_mut() {
                g.aberto = true;
            }
            let id = n.id.clone();
            a.mudar(|x| x.por(n, Some(&pai), usize::MAX));
            a.lateral.mostrar = Some(id);
        }));
    }

    pub fn novo_ambiente(&mut self) {
        self.mostrar(Pedir::novo("Novo ambiente", "Nome", "Criar").icone(Icone::Globo).texto("Um conjunto de variáveis, como Local, Homologação ou Produção.").pronto(|a: &mut Self, t, _| {
            let e = Ambiente::novo(t.trim(), vec![]);
            let id = e.id.clone();
            a.mudar(|x| {
                x.ativo = Some(e.id.clone());
                x.ambientes.push(e);
            });
            a.abrir_ambiente(&id);
        }));
    }

    pub fn renomear(&mut self, id: &str) {
        let id = id.to_owned();
        let solto = self.abas.iter().find_map(|a| a.editor().filter(|e| e.id == id && e.solto).map(|e| (a.chave, e.nome.clone())));
        let ambiente = self.arvore().ambientes.iter().find(|a| a.id == id).map(|a| a.nome.clone());
        let Some(nome) = solto.as_ref().map(|s| s.1.clone()).or(ambiente).or_else(|| self.no(&id).map(|n| n.nome.clone())) else { return };
        self.mostrar(Pedir::novo("Renomear", "Nome", "Renomear").icone(Icone::Editar).valor(nome).pronto(move |a: &mut Self, t, _| {
            let t = t.trim().to_owned();
            if let Some((c, _)) = solto {
                let _ = a.editor_de(c).map(|e| e.nome = t);
                return;
            }
            a.mudar(|x| {
                if let Some(e) = x.ambientes.iter_mut().find(|e| e.id == id) {
                    e.nome = t.clone();
                } else if let Some(n) = x.no_mut(&id) {
                    n.nome = t.clone();
                }
            });
            for e in a.abas.iter_mut().filter_map(|x| x.editor_mut()).filter(|e| e.id == id) {
                e.nome = t.clone();
            }
        }));
    }

    pub fn duplicar(&mut self, id: &str) {
        let Some(n) = self.no(id) else { return };
        let mut novo = n.clone();
        // O que está por salvar na aba também vai para a cópia.
        if let Some(e) = self.abas.iter().find_map(|a| a.editor().filter(|e| e.id == id)) {
            novo = No { conteudo: crate::nucleo::modelo::Conteudo::Request(Box::new(e.request.clone())), ..novo };
        }
        novo.trocar_ids();
        novo.nome = format!("{} cópia", novo.nome);
        let nova = novo.id.clone();
        let e_request = novo.e_request();
        let de = id.to_owned();
        self.mudar(|a| {
            let pai = a.linhagem(&de).last().map(|p| p.id.clone());
            let irmaos = pai.as_ref().and_then(|p| a.no(p)).map_or(a.collections.as_slice(), No::itens);
            let lugar = irmaos.iter().position(|n| n.id == de).map_or(usize::MAX, |i| i + 1);
            a.por(novo, pai.as_deref(), lugar)
        });
        self.lateral.mostrar = Some(nova.clone());
        if e_request {
            self.logo(move |a| a.abrir_request(&nova));
        }
    }

    pub fn favoritar(&mut self, id: &str) {
        let mut agora = false;
        self.mudar(|a| {
            if let Some(r) = a.no_mut(id).and_then(No::request_mut) {
                r.favorito = !r.favorito;
                agora = r.favorito;
            }
        });
        let id = id.to_owned();
        self.logo(move |a| a.abas.iter_mut().filter_map(|x| x.editor_mut()).filter(|e| e.id == id).for_each(|e| e.request.favorito = agora));
    }

    pub fn excluir(&mut self, id: &str) {
        let Some(n) = self.no(id) else { return };
        let (nome, quantos) = (n.nome.clone(), n.quantos());
        let id = id.to_owned();
        if n.e_request() || quantos == 0 {
            self.excluir_ja(&id);
        } else {
            self.mostrar(Pergunta::nova(format!("Excluir {nome}"), format!("Vai junto o que está dentro: {}. O histórico fica.", super::editor::quantos_requests(quantos)), "Excluir").perigo().sim(move |a: &mut Self, _| a.excluir_ja(&id)));
        }
    }

    fn excluir_ja(&mut self, id: &str) {
        let Some(Some((no, pai, lugar))) = self.mudar(|a| a.tirar(id)) else { return };
        let nome = no.nome.clone();
        // As abas do que saiu fecham, mas lembram o que estava por salvar para o caso de voltar.
        let mut ids = vec![no.id.clone()];
        fn juntar(n: &No, v: &mut Vec<String>) {
            for f in n.itens() {
                v.push(f.id.clone());
                juntar(f, v);
            }
        }
        juntar(&no, &mut ids);
        self.logo(move |a| {
            for c in a.abas.iter().filter(|x| ids.iter().any(|i| super::e_do_no(&x.c, i))).map(|x| x.chave).collect::<Vec<_>>() {
                a.fechar_ja(c);
            }
            a.dizer_com(TomDoRecado::Info, format!("{nome} foi excluído."), "Desfazer", move |a: &mut Self| {
                let volta = no.id.clone();
                a.mudar(|t| {
                    let pai = pai.filter(|p| t.no(p).is_some());
                    // Se a pasta dele também saiu, volta para a primeira collection que houver.
                    let pai = if no.e_request() { pai.or_else(|| t.collections.first().map(|c| c.id.clone())) } else { pai };
                    t.por(no, pai.as_deref(), lugar)
                });
                a.lateral.mostrar = Some(volta);
            });
        });
    }

    pub fn mover_para(&mut self, de: &str, para: &str, lugar: Lugar) {
        let a = self.arvore();
        if a.contem(de, para) {
            return;
        }
        let e_request = a.no(de).is_some_and(No::e_request);
        let (de, para) = (de.to_owned(), para.to_owned());
        let volta = self.arvore().collections.clone();
        let feito = self.mudar(|a| {
            let pai = if lugar == Lugar::Dentro { Some(para.clone()) } else { a.linhagem(&para).last().map(|p| p.id.clone()) };
            // Um request solto na raiz não existe: ele precisa de uma collection.
            if pai.is_none() && e_request {
                return false;
            }
            let Some((no, antes, _)) = a.tirar(&de) else { return false };
            let irmaos = pai.as_ref().and_then(|p| a.no(p)).map_or(a.collections.as_slice(), No::itens);
            let onde = irmaos.iter().position(|n| n.id == para).map_or(usize::MAX, |i| if lugar == Lugar::Depois { i + 1 } else { i });
            if lugar == Lugar::Dentro && let Some(g) = a.no_mut(&para).and_then(No::grupo_mut) {
                g.aberto = true;
            }
            a.por(no, pai.as_deref(), onde);
            antes != pai
        });
        self.lateral.mostrar = Some(de);
        // Trocar de pasta muda variáveis e acesso, então vale poder voltar.
        if feito == Some(true) {
            let onde = self.no(&para).map(|n| n.nome.clone()).unwrap_or_default();
            self.dizer_com(TomDoRecado::Info, if lugar == Lugar::Dentro { format!("Movido para {onde}.") } else { "Movido de pasta.".into() }, "Desfazer", move |a: &mut Self| { let _ = a.mudar(|t| t.collections = volta); });
        }
    }

    pub fn pedir_lugar(&mut self, id: &str) {
        let Some(n) = self.no(id) else { return };
        let (nome, e_request) = (n.nome.clone(), n.e_request());
        let id = id.to_owned();
        self.mostrar(Lugares {
            titulo: format!("Mover {nome}"),
            botao: "Mover",
            nome: None,
            lista: grupos(self.arvore(), Some(&id)),
            escolhido: self.arvore().linhagem(&id).last().map(|p| p.id.clone()),
            raiz: !e_request,
            busca: String::new(),
            pronto: Some(Box::new(move |a, pai, _| match pai {
                Some(p) => a.mover_para(&id, &p, Lugar::Dentro),
                None if !e_request => drop(a.mudar(|t| t.tirar(&id).map(|(n, _, _)| t.por(n, None, usize::MAX)))),
                None => {}
            })),
        });
    }

    /// Tira o segredo do arquivo e põe uma variável no lugar.
    pub fn levar_ao_cofre(&mut self, auth: &mut crate::nucleo::modelo::Auth, campos: &[(&'static str, &'static str)], de: &str) {
        let base_do_nome: String = base::texto::sem_acento(de).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let ativo = self.arvore().ambiente().map(|a| a.id.clone());
        let mut nomes = Vec::new();
        for (campo, nome) in campos {
            let valor = auth.campo(campo);
            let usados = |n: &str| self.arvore().globais.iter().chain(self.arvore().ambientes.iter().flat_map(|a| &a.valores)).any(|l| l.chave == n);
            let mut n = (*nome).to_owned();
            if usados(&n) {
                n = format!("{}_{nome}", base_do_nome.trim_matches('_'));
            }
            let mut i = 2;
            while usados(&n) {
                n = format!("{}_{nome}_{i}", base_do_nome.trim_matches('_'));
                i += 1;
            }
            auth.por(campo, &format!("{{{{{n}}}}}"));
            let l = crate::nucleo::modelo::Linha::segredo(n.clone(), valor);
            self.mudar(|a| match ativo.as_ref().and_then(|i| a.ambientes.iter_mut().find(|e| e.id == *i)) {
                Some(e) => e.valores.push(l),
                None => a.globais.push(l),
            });
            nomes.push(format!("{{{{{n}}}}}"));
        }
        let onde = self.arvore().ambiente().map_or("nas globais".into(), |a| format!("no ambiente {}", a.nome));
        self.dizer(TomDoRecado::Certo, format!("Guardado no cofre como {}, {onde}. Salve o request.", nomes.join(" e ")));
    }

    pub fn excluir_ambiente(&mut self, id: &str) {
        if id == GLOBAIS {
            return;
        }
        let id = id.to_owned();
        let mut tirado = None;
        self.mudar(|a| {
            if let Some(i) = a.ambientes.iter().position(|e| e.id == id) {
                tirado = Some((i, a.ambientes.remove(i), a.ativo.clone()));
                if a.ativo.as_ref() == Some(&id) {
                    a.ativo = None;
                }
            }
        });
        let Some((i, e, ativo)) = tirado else { return };
        self.logo(move |a| {
            a.acompanhar_a_arvore();
            a.dizer_com(TomDoRecado::Info, format!("O ambiente {} foi excluído.", e.nome), "Desfazer", move |a: &mut Self| {
                a.mudar(|t| {
                    let i = i.min(t.ambientes.len());
                    t.ambientes.insert(i, e);
                    t.ativo = ativo;
                });
            });
        });
    }

    pub fn copiar_curl(&mut self, id: &str) {
        let aberto: Option<(String, Request)> = self.abas.iter().find_map(|a| a.editor().filter(|e| e.id == id).map(|e: &Editor| (e.nome.clone(), e.request.clone())));
        let Some((nome, r)) = aberto.or_else(|| self.no(id).and_then(|n| Some((n.nome.clone(), n.como_request()?.clone())))) else { return };
        let Some(t) = self.trabalho(id, &nome, &r) else { return };
        let t = crate::nucleo::codigo_gerado::gerar(crate::nucleo::codigo_gerado::Linguagem::Curl, &t.preparar(true));
        self.copiar(&t, "cURL copiado, com os segredos ainda como variáveis.");
    }
}

/// Um nome a partir do endereço, como `GET /users/{id}`.
fn nome_pela_url(r: &Request) -> Option<String> {
    let sem = r.url.split_once("://").map_or(r.url.as_str(), |(_, x)| x);
    let caminho = sem.split(['?', '#']).next()?.trim_end_matches('/');
    let fim = caminho.rsplit('/').take(2).collect::<Vec<_>>();
    let t = fim.into_iter().rev().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/");
    (!t.is_empty()).then_some(t)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn nome_e_lugares() {
        assert_eq!(nome_pela_url(&Request::novo("GET", "{{base}}/v1/users/?a=1")).as_deref(), Some("v1/users"));
        assert_eq!(nome_pela_url(&Request::novo("GET", "https://a.com")).as_deref(), Some("a.com"));
        let p = No::pasta("p", vec![No::pasta("q", vec![])]);
        let id = p.id.clone();
        let a = Arvore { collections: vec![No::collection("c", vec![p]), No::collection("d", vec![])], ..Default::default() };
        assert_eq!(grupos(&a, None).iter().map(|g| (g.1.as_str(), g.2)).collect::<Vec<_>>(), [("c", 0), ("p", 1), ("q", 2), ("d", 0)]);
        assert_eq!(grupos(&a, Some(&id)).len(), 2);
    }
}
