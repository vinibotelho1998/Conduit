//! Usa o app como uma pessoa: clica, digita, envia, e confere no servidor e no disco o que aconteceu.
mod comum;
use base::{moldura::ComMoldura, prova::Prova};
use comum::Cena;
use conduit::{
    nucleo::modelo::{Modo, No},
    tela::{Conduit, Pedido, Vista, abas::Conteudo, chegou::Chegou},
};
use egui::{Key, Modifiers};
use std::{fs, path::PathBuf, sync::Arc};

struct Uso {
    cena: Cena,
    a: Conduit,
    p: Prova,
}

const TELA: (f32, f32) = (1320., 840.);

impl Uso {
    fn novo() -> Self {
        let cena = Cena::nova();
        let (a, p) = cena.app(TELA, true);
        let mut u = Self { cena, a, p };
        u.quieto();
        u
    }
    fn quieto(&mut self) {
        for _ in 0..20 {
            self.p.quadro(&mut self.a);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.p.esperar(&mut self.a, "as tarefas acabarem", |a, _| a.tarefas.abertas() == 0 && a.abas.iter().all(|x| x.editor().is_none_or(|e| e.envio.is_none())));
    }
    fn clicar(&mut self, nome: &str) {
        self.p.clicar(&mut self.a, nome);
        self.quieto();
    }
    fn menu(&mut self, em: &str, item: &str) {
        self.p.menu(&mut self.a, em);
        self.clicar(item);
    }
    fn escrever(&mut self, campo: &str, texto: &str) {
        self.p.preencher(&mut self.a, campo, texto);
        self.quieto();
    }
    fn tecla(&mut self, m: Modifiers, k: Key) {
        self.p.tecla(&mut self.a, m, k);
        self.quieto();
    }
    fn pedir(&mut self, p: Pedido) {
        self.a.pedir(p);
        self.quieto();
    }
    fn tem(&self, t: &str) {
        assert!(self.p.tem(t), "não vi \"{t}\":\n{}", self.p.lista());
    }
    fn nao_tem(&self, t: &str) {
        assert!(!self.p.tem(t), "não devia ver \"{t}\":\n{}", self.p.lista());
    }
    fn resposta(&mut self) -> Arc<Chegou> {
        self.a.editor_atual().and_then(|e| e.quadro.chegou.clone()).expect("nenhuma resposta")
    }
    fn achar(&self, nome: &str) -> No {
        let mut v = None;
        self.a.arvore().andar(&mut |n, _| {
            if n.nome == nome {
                v = Some(n.clone());
            }
        });
        v.unwrap_or_else(|| panic!("não achei {nome} na árvore"))
    }
    fn pasta(&self) -> PathBuf {
        self.a.ws.as_ref().unwrap().w.pasta.clone()
    }
    /// Tudo o que está escrito no workspace, menos o cofre.
    fn escrito(&self) -> String {
        fn ler(p: &std::path::Path, s: &mut String) {
            for e in fs::read_dir(p).unwrap().flatten() {
                let p = e.path();
                if p.file_name().is_some_and(|n| n == ".secrets") {
                    continue;
                }
                if p.is_dir() { ler(&p, s) } else { s.push_str(&format!("\n--- {}\n{}", p.display(), fs::read_to_string(&p).unwrap_or_default())) }
            }
        }
        let mut s = String::new();
        ler(&self.pasta(), &mut s);
        s
    }
}

#[test]
fn escreve_e_envia() {
    let mut u = Uso::novo();
    u.pedir(Pedido::NovoRequest);
    let url = u.cena.servidor.url("/eco?a=1");
    u.escrever("Endereço", &url);
    u.clicar("Headers");
    u.escrever("Novo nome", "X-Teste");
    u.escrever("Valor de X-Teste", "olá");
    u.tecla(Modifiers::COMMAND, Key::Enter);
    let v = u.cena.servidor.ultimo();
    assert_eq!(v.linha, "GET /eco?a=1 HTTP/1.1");
    assert_eq!(v.header("x-teste"), Some("olá"), "{v:?}");
    assert_eq!(u.resposta().status, 200);
    u.clicar("Params");
    assert_eq!(u.a.editor_atual().unwrap().request.params[0].chave, "a");
}

#[test]
fn token_de_um_vai_para_o_outro() {
    let mut u = Uso::novo();
    u.clicar("Clientes");
    u.clicar("Quem sou eu");
    u.pedir(Pedido::Enviar);
    // Sem o token ainda, nada sai.
    u.tem("Sem valor aqui: token.");
    assert!(u.cena.servidor.vistos.lock().unwrap().is_empty());
    u.clicar("Entrar");
    u.pedir(Pedido::Enviar);
    assert_eq!(u.cena.servidor.ultimo().corpo, b"{\n  \"email\": \"ana@exemplo.test\",\n  \"senha\": \"segredo-de-mentira\"\n}");
    assert!(u.resposta().conferidas.iter().all(|c| c.certo));
    u.clicar("Quem sou eu");
    u.pedir(Pedido::Enviar);
    assert_eq!(u.cena.servidor.ultimo().header("authorization"), Some("Bearer tk_9f2c71"));
    assert_eq!(u.resposta().status, 200);
    // O segredo não fica escrito em lugar nenhum fora do cofre.
    u.a.gravar_ja();
    let t = u.escrito();
    assert!(!t.contains("segredo-de-mentira"), "{t}");
}

#[test]
fn salva_numa_collection_e_volta() {
    let mut u = Uso::novo();
    u.pedir(Pedido::NovoRequest);
    u.escrever("Endereço", "{{base}}/vazio");
    u.pedir(Pedido::Salvar);
    u.escrever("Nome do request", "Nada volta");
    u.clicar("Fretes");
    u.clicar("Salvar");
    let n = u.achar("Nada volta");
    assert_eq!(n.como_request().unwrap().url, "{{base}}/vazio");
    assert!(u.a.arvore().caminho(&n.id).starts_with("Fretes"), "{}", u.a.arvore().caminho(&n.id));
    u.a.gravar_ja();
    assert!(u.escrito().contains("/vazio"));
    // Muda, e o disco só muda quando se salva.
    u.escrever("Endereço", "{{base}}/outro");
    u.a.gravar_ja();
    assert!(!u.escrito().contains("url: \"{{base}}/outro\"") && u.achar("Nada volta").como_request().unwrap().url == "{{base}}/vazio");
    u.tecla(Modifiers::COMMAND, Key::S);
    assert_eq!(u.achar("Nada volta").como_request().unwrap().url, "{{base}}/outro");
}

#[test]
fn abas_e_rascunhos_voltam_ao_reabrir() {
    let mut u = Uso::novo();
    u.clicar("Foto");
    u.escrever("Endereço", "{{base}}/foto?mudei=1");
    u.pedir(Pedido::NovoRequest);
    u.escrever("Endereço", "http://solto.test/x");
    u.a.gravar_ja();
    let (mut b, mut p) = u.cena.primeira(TELA, true);
    p.assentar(&mut b);
    assert_eq!(b.abas.len(), 2, "{}", p.lista());
    let urls: Vec<_> = b.abas.iter().filter_map(|a| a.editor()).map(|e| (e.request.url_inteira(), e.sujo)).collect();
    assert_eq!(urls, [("{{base}}/foto?mudei=1".to_owned(), true), ("http://solto.test/x".to_owned(), true)]);
    assert_eq!(u.achar("Foto").como_request().unwrap().url, "{{base}}/foto");
}

#[test]
fn renomeia_duplica_exclui_e_desfaz() {
    let mut u = Uso::novo();
    u.menu("Foto", "Renomear");
    u.escrever("Nome", "Retrato");
    u.clicar("Renomear");
    u.achar("Retrato");
    u.menu("Retrato", "Duplicar");
    let quantos = u.a.arvore().total();
    u.menu("Produtos", "Excluir");
    if u.p.achar("Excluir").is_some() {
        u.clicar("Excluir");
    }
    assert_eq!(u.a.arvore().total(), quantos - 4);
    u.clicar("Desfazer");
    assert_eq!(u.a.arvore().total(), quantos);
    u.achar("Criar produto");
}

#[test]
fn arrasta_para_outra_pasta() {
    let mut u = Uso::novo();
    let onde = |u: &Uso, n: &str| u.p.achar(n).unwrap().onde.center();
    let (de, para) = (onde(&u, "Foto"), onde(&u, "Clientes"));
    u.p.arrastar(&mut u.a, de, para);
    u.quieto();
    let f = u.achar("Foto");
    assert_eq!(u.a.arvore().caminho(&f.id), "Loja / Clientes / Foto");
}

#[test]
fn ambiente_troca_e_o_segredo_fica_no_cofre() {
    let mut u = Uso::novo();
    u.clicar("Ambiente Local");
    u.clicar("Homologação");
    assert_eq!(u.a.arvore().ambiente().unwrap().nome, "Homologação");
    let id = u.a.arvore().ambiente().unwrap().id.clone();
    u.pedir(Pedido::EditarAmbiente(id));
    // A linha do fim é a que começa uma nova.
    let v = u.a.arvore().ambiente().unwrap().valores.len();
    u.p.preencher(&mut u.a, "Novo nome", "chave");
    u.quieto();
    assert_eq!(u.a.arvore().ambiente().unwrap().valores.len(), v + 1);
    u.escrever("Valor de chave", "xyz-secreto");
    let id = u.a.arvore().ambiente().unwrap().id.clone();
    u.a.mudar(|a| a.ambientes.iter_mut().find(|e| e.id == id).unwrap().valores.last_mut().unwrap().secreta = true);
    u.a.gravar_ja();
    assert!(!u.escrito().contains("xyz-secreto"));
    let (b, _) = u.cena.primeira(TELA, true);
    let l = b.arvore().ambiente().unwrap().valores.last().unwrap().clone();
    assert_eq!((l.chave.as_str(), l.valor.as_str(), l.secreta), ("chave", "xyz-secreto", true));
}

#[test]
fn cola_curl_no_endereco() {
    let mut u = Uso::novo();
    u.clicar("Foto");
    let url = u.cena.servidor.url("/eco");
    u.escrever("Endereço", &format!("curl -X PUT '{url}?z=9' -H 'X-A: b' --data-raw '{{\"q\":1}}'"));
    let r = u.a.editor_atual().unwrap().request.clone();
    assert_eq!((r.metodo.as_str(), r.url_inteira().as_str(), r.corpo.modo, r.corpo.texto.as_str()), ("PUT", format!("{url}?z=9").as_str(), Modo::Json, "{\"q\":1}"));
    u.pedir(Pedido::Enviar);
    let v = u.cena.servidor.ultimo();
    assert_eq!((v.linha.as_str(), v.header("x-a"), &v.corpo[..]), ("PUT /eco?z=9 HTTP/1.1", Some("b"), &b"{\"q\":1}"[..]));
}

#[test]
fn importa_e_desfaz() {
    let mut u = Uso::novo();
    let arq = u.cena.raiz.join("vinda.json");
    fs::write(&arq, r#"{"info":{"name":"Loja","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},"item":[{"name":"Vinda","request":{"method":"GET","url":"http://x.test/a","auth":{"type":"bearer","bearer":[{"key":"token","value":"escrito-aqui"}]}}}]}"#).unwrap();
    u.a.importar(&arq);
    u.quieto();
    u.tem("Do Postman");
    u.tem("credencial veio");
    u.clicar("Trazer");
    // Já havia uma Loja, então a nova ganha número.
    u.achar("Loja 2");
    u.achar("Vinda");
    u.clicar("Desfazer");
    assert_eq!(u.a.arvore().collections.len(), 2);
}

#[test]
fn roda_a_pasta_inteira() {
    let mut u = Uso::novo();
    u.menu("Produtos", "Rodar tudo");
    assert!(matches!(u.a.abas.last().unwrap().c, Conteudo::Rodar(_)));
    u.a.comecar_a_rodar(u.a.atual);
    u.p.esperar(&mut u.a, "rodar", |a, _| a.aba_atual_rodando().is_some_and(|r| !r.2));
    assert_eq!(u.a.aba_atual_rodando(), Some((2, 2, false)));
    assert_eq!(u.cena.servidor.vistos.lock().unwrap().len(), 4);
    u.clicar("Trocar preço");
    u.tem("não existe");
}

#[test]
fn historico_reabre_e_compara() {
    let mut u = Uso::novo();
    u.clicar("Listar produtos");
    u.pedir(Pedido::Enviar);
    u.clicar("Quebrou");
    u.pedir(Pedido::Enviar);
    u.pedir(Pedido::Vista(Vista::Historico));
    assert_eq!(u.a.ws.as_ref().unwrap().historico.lista.len(), 2);
    u.clicar("Listar produtos");
    assert!(matches!(u.a.abas.last().unwrap().c, Conteudo::Envio(_)), "{}", u.p.lista());
    u.tem("Cafeteira");
    let c = u.a.abas.iter().find_map(|a| a.editor().and_then(|e| e.quadro.chegou.clone())).unwrap();
    u.a.comecar_a_comparar(c);
    u.quieto();
    u.clicar("Quebrou");
    u.quieto();
    assert!(matches!(u.a.abas.last().unwrap().c, Conteudo::Comparar(_)), "{}", u.p.lista());
}

#[test]
fn le_o_que_mudou_por_fora() {
    let mut u = Uso::novo();
    u.a.gravar_ja();
    fn achar(p: &std::path::Path, t: &str) -> Option<PathBuf> {
        fs::read_dir(p).unwrap().flatten().map(|e| e.path()).find_map(|p| if p.is_dir() { achar(&p, t) } else { fs::read_to_string(&p).is_ok_and(|x| x.contains(t)).then_some(p) })
    }
    let f = achar(&u.pasta().join("collections"), "/quebrou").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&f, fs::read_to_string(&f).unwrap().replace("/quebrou", "/consertado")).unwrap();
    u.a.reler();
    u.quieto();
    assert_eq!(u.achar("Quebrou").como_request().unwrap().url, "{{base}}/consertado");
}

#[test]
fn json_vira_variavel() {
    let mut u = Uso::novo();
    u.clicar("Listar produtos");
    u.pedir(Pedido::Enviar);
    u.p.menu(&mut u.a, "id 40");
    u.quieto();
    u.clicar("Guardar numa variável");
    u.quieto();
    u.tem("itens[0].id vai para esta variável");
    u.nao_tem("não achei");
}
