//! Passa por todas as telas no claro e no escuro. Com CONDUIT_FOTOS, grava as imagens na pasta dada.
mod comum;
use base::{moldura::ComMoldura, prova::Prova};
use comum::Cena;
use conduit::tela::{Conduit, Pedido, Vista};

fn foto(p: &mut Prova, a: &mut Conduit, nome: &str) {
    if let Some(d) = std::env::var_os("CONDUIT_FOTOS") {
        p.foto(a, std::path::Path::new(&d).join(format!("{nome}.png")));
    }
}

fn modos() -> impl Iterator<Item = (&'static str, bool)> {
    let quais = std::env::var("CONDUIT_QUAIS").unwrap_or_default();
    [("escuro", true), ("claro", false)].into_iter().filter(move |m| quais.is_empty() || quais.contains(m.0))
}

fn enviar(p: &mut Prova, a: &mut Conduit, nome: &str) {
    p.clicar(a, nome);
    a.pedir(Pedido::Enviar);
    p.assentar(a);
    p.esperar(a, nome, |a, _| a.abas.iter().all(|x| x.editor().is_none_or(|e| e.envio.is_none())));
    p.assentar(a);
}

#[test]
fn principal() {
    for (modo, escuro) in modos() {
        let cena = Cena::nova();
        let (mut a, mut p) = cena.primeira((1320., 840.), escuro);
        foto(&mut p, &mut a, &format!("{modo}-00-primeira"));
        drop((a, p));
        let cena = Cena::nova();
        let (mut a, mut p) = cena.app((1320., 840.), escuro);
        foto(&mut p, &mut a, &format!("{modo}-01-vazio"));
        enviar(&mut p, &mut a, "Listar produtos");
        foto(&mut p, &mut a, &format!("{modo}-02-lista"));
        enviar(&mut p, &mut a, "Entrar");
        foto(&mut p, &mut a, &format!("{modo}-03-entrar"));
        enviar(&mut p, &mut a, "Foto");
        foto(&mut p, &mut a, &format!("{modo}-04-imagem"));
        enviar(&mut p, &mut a, "Quebrou");
        foto(&mut p, &mut a, &format!("{modo}-05-erro"));
        a.pedir(Pedido::Vista(Vista::Historico));
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-06-historico"));
        a.pedir(Pedido::Vista(Vista::Servidores));
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-07-servidores"));
    }
}

/// Cada seção do editor e da resposta, com dados dentro.
#[test]
fn secoes() {
    for (modo, escuro) in modos() {
        let cena = Cena::nova();
        let (mut a, mut p) = cena.app((1320., 840.), escuro);
        enviar(&mut p, &mut a, "Listar produtos");
        for s in ["Headers", "Corpo", "Acesso", "Depois", "Notas"] {
            p.clicar(&mut a, s);
            p.assentar(&mut a);
            foto(&mut p, &mut a, &format!("{modo}-1-{}", s.to_lowercase()));
        }
        for s in ["Testes", "Tempo", "Enviado", "Cookies"] {
            p.clicar(&mut a, s);
            p.assentar(&mut a);
            foto(&mut p, &mut a, &format!("{modo}-2-{}", s.to_lowercase()));
        }
        a.pedir(Pedido::Renomear);
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-3-renomear"));
    }
}

#[test]
fn janelas() {
    for (modo, escuro) in modos() {
        let cena = Cena::nova();
        let (mut a, mut p) = cena.app((1320., 840.), escuro);
        enviar(&mut p, &mut a, "Entrar");
        for (nome, pedido) in [
            ("paleta", Pedido::Paleta),
            ("codigo", Pedido::Codigo),
            ("importar", Pedido::Importar),
            ("colar", Pedido::ColarCurl),
            ("exportar", Pedido::Exportar),
            ("cookies", Pedido::Cookies),
            ("certificados", Pedido::Certificados),
            ("workspaces", Pedido::Workspaces),
            ("ajustes", Pedido::Ajustes),
            ("teclas", Pedido::Teclas),
            ("sobre", Pedido::Sobre),
            ("servidor", Pedido::NovoServidor),
            ("excluir", Pedido::Excluir),
        ] {
            a.pedir(pedido);
            p.assentar(&mut a);
            foto(&mut p, &mut a, &format!("{modo}-4-{nome}"));
            a.moldura.dialogos.clear();
            a.moldura.paleta.aberta = false;
            p.assentar(&mut a);
        }
        for (nome, pedido) in [("console", Pedido::Console), ("em-pe", Pedido::EmPe), ("variaveis", Pedido::Variaveis), ("globais", Pedido::Globais)] {
            a.pedir(pedido);
            p.assentar(&mut a);
            foto(&mut p, &mut a, &format!("{modo}-5-{nome}"));
        }
        p.tecla(&mut a, egui::Modifiers::NONE, egui::Key::Escape);
        let id = a.arvore().ambientes[0].id.clone();
        a.pedir(Pedido::EditarAmbiente(id));
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-5-ambiente"));
        let id = a.arvore().collections[0].id.clone();
        a.abrir_grupo(&id);
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-5-collection"));
        a.abrir_rodar(&id);
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-6-rodar"));
    }
}

/// O que aparece no meio do uso: acesso preenchido, formulário, menus, andamento e falhas.
#[test]
fn situacoes() {
    for (modo, escuro) in modos() {
        let cena = Cena::nova();
        let (mut a, mut p) = cena.app((1320., 840.), escuro);
        p.clicar(&mut a, "Clientes");
        p.clicar(&mut a, "Quem sou eu");
        a.pedir(Pedido::Enviar);
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-7-falta-variavel"));
        p.clicar(&mut a, "Acesso");
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-7-acesso"));
        p.clicar(&mut a, "Fretes");
        p.clicar(&mut a, "Calcular");
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-7-formulario"));
        p.clicar(&mut a, "Tudo aos poucos");
        a.pedir(Pedido::Enviar);
        p.esperar(&mut a, "chegar algo", |_, p| p.tem("linha 5"));
        assert!(p.tem("recebendo"));
        foto(&mut p, &mut a, &format!("{modo}-7-andamento"));
        a.pedir(Pedido::Parar);
        p.esperar(&mut a, "parar", |a, _| a.abas.iter().all(|x| x.editor().is_none_or(|e| e.envio.is_none())));
        p.assentar(&mut a);
        // O que tinha chegado continua à vista.
        assert!(p.tem("linha 5") && p.tem("Você cancelou antes do fim"));
        foto(&mut p, &mut a, &format!("{modo}-7-cancelado"));
        p.menu(&mut a, "Listar produtos");
        foto(&mut p, &mut a, &format!("{modo}-7-menu"));
        p.tecla(&mut a, egui::Modifiers::NONE, egui::Key::Escape);
        p.clicar(&mut a, "Workspace Meu workspace");
        foto(&mut p, &mut a, &format!("{modo}-7-workspaces"));
        p.tecla(&mut a, egui::Modifiers::NONE, egui::Key::Escape);
        p.clicar(&mut a, "Ambiente Local");
        foto(&mut p, &mut a, &format!("{modo}-7-ambientes"));
        p.tecla(&mut a, egui::Modifiers::NONE, egui::Key::Escape);
        let id = a.arvore().collections[0].id.clone();
        a.abrir_rodar(&id);
        a.comecar_a_rodar(a.atual);
        p.esperar(&mut a, "rodar", |a, _| a.aba_atual_rodando().is_some_and(|(c, e, _)| c + e >= 9));
        foto(&mut p, &mut a, &format!("{modo}-7-rodando"));
        // Um endereço em que ninguém atende.
        a.abrir_solto("Sem ninguém", conduit::nucleo::modelo::Request::novo("GET", "http://127.0.0.1:9/nada"));
        a.pedir(Pedido::Enviar);
        p.esperar(&mut a, "falhar", |a, _| a.abas.iter().filter(|x| x.chave == a.atual).all(|x| x.editor().is_none_or(|e| e.envio.is_none())));
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-7-falha"));
    }
}

/// O que quase ninguém vê: a janela no menor tamanho, a comparação, a chegada de um arquivo e a ficha do servidor por chave.
#[test]
fn cantos() {
    for (modo, escuro) in modos() {
        let cena = Cena::nova();
        let (mut a, mut p) = cena.app((820., 540.), escuro);
        enviar(&mut p, &mut a, "Listar produtos");
        foto(&mut p, &mut a, &format!("{modo}-8-pequena"));
        a.pedir(Pedido::Vista(Vista::Servidores));
        p.assentar(&mut a);
        p.menu(&mut a, "Arquivos da loja");
        p.clicar(&mut a, "Editar");
        p.clicar(&mut a, "Arquivo de chave");
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-8-ficha"));
        drop((a, p));
        let (mut a, mut p) = cena.app((1320., 840.), escuro);
        enviar(&mut p, &mut a, "Listar produtos");
        let um = a.editor_atual().unwrap().quadro.chegou.clone().unwrap();
        enviar(&mut p, &mut a, "Entrar");
        a.pedir(Pedido::Vista(Vista::Historico));
        p.assentar(&mut a);
        a.comecar_a_comparar(um);
        p.assentar(&mut a);
        p.clicar(&mut a, "Entrar");
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-8-comparar"));
        let arq = cena.raiz.join("vinda.json");
        std::fs::write(&arq, r#"{"info":{"name":"Loja","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},"item":[{"name":"Vinda","request":{"method":"GET","url":"http://x.test/a","auth":{"type":"bearer","bearer":[{"key":"token","value":"escrito-aqui"}]}}}]}"#).unwrap();
        a.importar(&arq);
        p.esperar(&mut a, "a prévia", |_, p| p.tem("Trazer"));
        p.assentar(&mut a);
        foto(&mut p, &mut a, &format!("{modo}-8-importar"));
    }
}
