//! Um servidor de mentira e um workspace inventado, para provar as telas sem tocar em nada da pessoa.
#![allow(dead_code)]
use base::prova::Prova;
use conduit::{
    nucleo::{
        modelo::{Ambiente, Auth, Conta, Linha, Modo, No, Regra, Request, TipoDeAuth},
        sftp::{Entrar, Perfil},
    },
    tela::{Ajustes, Conduit, MARCA},
};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Um pedido como o servidor viu.
#[derive(Clone, Debug)]
pub struct Visto {
    pub linha: String,
    pub headers: Vec<String>,
    pub corpo: Vec<u8>,
}

impl Visto {
    pub fn header(&self, nome: &str) -> Option<&str> {
        self.headers.iter().find_map(|h| h.split_once(": ").filter(|(k, _)| k.eq_ignore_ascii_case(nome)).map(|(_, v)| v))
    }
}

pub struct Servidor {
    pub porta: u16,
    pub vistos: Arc<Mutex<Vec<Visto>>>,
    pub pedidos: Arc<AtomicUsize>,
}

impl Servidor {
    pub fn novo() -> Self {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let s = Self { porta: l.local_addr().unwrap().port(), vistos: Default::default(), pedidos: Default::default() };
        let (v, n) = (s.vistos.clone(), s.pedidos.clone());
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (v, n) = (v.clone(), n.clone());
                std::thread::spawn(move || atender(c, &v, &n));
            }
        });
        s
    }
    pub fn url(&self, c: &str) -> String {
        format!("http://127.0.0.1:{}{c}", self.porta)
    }
    pub fn ultimo(&self) -> Visto {
        self.vistos.lock().unwrap().last().cloned().expect("nenhum pedido chegou")
    }
}

fn atender(mut c: TcpStream, vistos: &Mutex<Vec<Visto>>, n: &AtomicUsize) -> Option<()> {
    let mut r = BufReader::new(c.try_clone().ok()?);
    let mut linha = String::new();
    r.read_line(&mut linha).ok()?;
    let mut headers = Vec::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h).ok()?;
        let h = h.trim_end().to_owned();
        if h.is_empty() {
            break;
        }
        headers.push(h);
    }
    let mut p = Visto { linha: linha.trim_end().into(), headers, corpo: vec![] };
    let t = p.header("content-length").and_then(|x| x.parse().ok()).unwrap_or(0usize);
    p.corpo = vec![0; t];
    r.read_exact(&mut p.corpo).ok()?;
    let vez = n.fetch_add(1, Ordering::Relaxed);
    let mut partes = p.linha.split(' ');
    let (metodo, url) = (partes.next()?.to_owned(), partes.next()?.to_owned());
    let caminho = url.split('?').next()?.to_owned();
    let auth = p.header("authorization").map(str::to_owned);
    vistos.lock().unwrap().push(p.clone());
    let json = "Content-Type: application/json; charset=utf-8\r\n";
    let (status, extra, corpo): (&str, String, Vec<u8>) = match caminho.as_str() {
        "/produtos" if metodo == "POST" => ("201 Created", format!("{json}Location: /produtos/48\r\n"), r#"{"id":48,"nome":"Moedor manual","preco":189.9,"criado":"2026-12-22T03:40:00Z"}"#.into()),
        "/produtos" => ("200 OK", format!("{json}X-Request-Id: 7f3a9c21-44d0-4c55-9d5e-2a6f0b8e1c77\r\nCache-Control: max-age=60\r\nSet-Cookie: visita={vez}; Path=/\r\nServer: loja/2.4\r\n"), produtos().into()),
        "/entrar" => ("200 OK", format!("{json}Set-Cookie: sessao=ab12cd34; Path=/; HttpOnly\r\n"), r#"{"token":"tk_9f2c71","validade":3600,"usuario":{"id":7,"nome":"Ana Prado"}}"#.into()),
        "/eu" if auth.is_none() => ("401 Unauthorized", format!("{json}WWW-Authenticate: Bearer\r\n"), r#"{"erro":"token ausente"}"#.into()),
        "/eu" => ("200 OK", json.into(), format!(r#"{{"id":7,"nome":"Ana Prado","auth":{}}}"#, serde_json::to_string(&auth).unwrap()).into()),
        "/quebrou" => ("500 Internal Server Error", format!("{json}X-Trace-Id: 00-4bf92f3577b34da6\r\n"), r#"{"erro":"estoque indisponível","tentativa":3}"#.into()),
        "/pagina" => ("200 OK", "Content-Type: text/html; charset=utf-8\r\n".into(), "<!doctype html>\n<html lang=\"pt\">\n  <head><title>Loja</title></head>\n  <body>\n    <h1>Olá</h1>\n    <p class=\"aviso\">Fechado para balanço.</p>\n  </body>\n</html>\n".into()),
        "/foto" => ("200 OK", "Content-Type: image/png\r\n".into(), foto()),
        "/vazio" => ("204 No Content", String::new(), vec![]),
        "/bytes" => ("200 OK", "Content-Type: application/octet-stream\r\n".into(), (0..=255u8).cycle().take(5000).collect()),
        "/ir" => ("302 Found", "Location: /produtos\r\n".into(), vec![]),
        "/grande" => ("200 OK", json.into(), format!("[{}]", (0..60_000).map(|i| format!("{{\"id\":{i},\"nome\":\"Item {i}\",\"ativo\":{}}}", i % 3 == 0)).collect::<Vec<_>>().join(",")).into()),
        "/lento" => {
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n").ok()?;
            for i in 0..200 {
                let t = format!("linha {i} chegando aos poucos\n");
                write!(c, "{:x}\r\n{t}\r\n", t.len()).ok()?;
                std::thread::sleep(Duration::from_millis(40));
            }
            c.write_all(b"0\r\n\r\n").ok()?;
            return None;
        }
        "/cair" => return None,
        "/eco" => ("200 OK", json.into(), serde_json::to_vec(&serde_json::json!({"metodo": metodo, "url": url, "headers": p.headers, "corpo": String::from_utf8_lossy(&p.corpo)})).unwrap()),
        _ => ("404 Not Found", json.into(), r#"{"erro":"não existe"}"#.into()),
    };
    write!(c, "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n", corpo.len()).ok()?;
    c.write_all(&corpo).ok()
}

fn produtos() -> String {
    let v: Vec<_> = ["Cafeteira", "Filtro de papel", "Xícara", "Açúcar mascavo", "Garrafa térmica", "Balança de cozinha", "Chaleira de bico fino", "Coador de pano"]
        .iter()
        .enumerate()
        .map(|(i, n)| serde_json::json!({"id": 40 + i, "nome": n, "preco": 12.5 * (i + 1) as f64, "estoque": if i == 3 { serde_json::Value::Null } else { (i * 7).into() }, "ativo": i != 5, "foto": format!("https://loja.exemplo.test/fotos/{}.png", 40 + i), "etiquetas": ["cozinha", if i % 2 == 0 { "novo" } else { "oferta" }]}))
        .collect();
    serde_json::to_string(&serde_json::json!({"itens": v, "pagina": {"atual": 1, "total": 4, "proxima": "/produtos?pagina=2"}, "gerado": "2026-12-22T03:40:11Z"})).unwrap()
}

fn foto() -> Vec<u8> {
    let mut i = image::RgbaImage::new(320, 200);
    for (x, y, p) in i.enumerate_pixels_mut() {
        *p = image::Rgba([(x * 255 / 320) as u8, 120, (y * 255 / 200) as u8, if (x as i32 - 160).pow(2) + (y as i32 - 100).pow(2) < 7000 { 255 } else { 90 }]);
    }
    let mut b = std::io::Cursor::new(Vec::new());
    i.write_to(&mut b, image::ImageFormat::Png).unwrap();
    b.into_inner()
}

pub struct Cena {
    pub raiz: PathBuf,
    pub servidor: Servidor,
}

impl Drop for Cena {
    fn drop(&mut self) {
        if std::env::var_os("CONDUIT_GUARDAR").is_none() {
            let _ = fs::remove_dir_all(&self.raiz);
        }
    }
}

pub fn l(k: &str, v: &str) -> Linha {
    Linha::nova(k, v)
}

fn request(nome: &str, metodo: &str, url: &str, f: impl FnOnce(&mut Request)) -> No {
    let mut r = Request::novo(metodo, url);
    f(&mut r);
    r.separar_query();
    No::request(nome, r)
}

impl Cena {
    pub fn nova() -> Self {
        static VEZ: AtomicU32 = AtomicU32::new(0);
        let onde = std::env::temp_dir();
        let raiz = onde.join(format!("conduit-prova-{}-{}", std::process::id(), VEZ.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(raiz.join("conta")).unwrap();
        Self { raiz, servidor: Servidor::novo() }
    }

    /// O app vazio, como na primeira vez.
    pub fn primeira(&self, tamanho: (f32, f32), escuro: bool) -> (Conduit, Prova) {
        let p = Prova::nova(MARCA, tamanho.0, tamanho.1, escuro).com_letras_do_sistema();
        let mut a = Conduit::com(&p.ctx, &self.raiz.join("dados"), &self.raiz.join("conta"), Ajustes::default());
        let mut p = p;
        p.assentar(&mut a);
        (a, p)
    }

    /// Com um workspace parecido com o de alguém que trabalha.
    pub fn app(&self, tamanho: (f32, f32), escuro: bool) -> (Conduit, Prova) {
        let dados = self.raiz.join("dados");
        fs::create_dir_all(&dados).unwrap();
        fs::write(dados.join("preferencias.json"), r#"{"exemplosDispensados": true}"#).unwrap();
        let (mut a, mut p) = self.primeira(tamanho, escuro);
        let base = self.servidor.url("");
        a.mudar(|t| {
            let mut loja = No::collection("Loja", vec![
                request("Entrar", "POST", "{{base}}/entrar", |r| {
                    r.corpo.modo = Modo::Json;
                    r.corpo.texto = "{\n  \"email\": \"ana@exemplo.test\",\n  \"senha\": \"{{senha}}\"\n}".into();
                    r.regras = vec![Regra { onde: "$.token".into(), conta: Conta::Guardar, alvo: "token".into() }, Regra { onde: "status".into(), conta: Conta::Igual, alvo: "200".into() }];
                    r.docs = "Troca e-mail e senha por um **token**.\n\nO token vai para a variável `token`.".into();
                }),
                No::pasta("Produtos", vec![
                    request("Listar produtos", "GET", "{{base}}/produtos?pagina=1&ordem=nome", |r| {
                        r.favorito = true;
                        r.headers = vec![l("Accept", "application/json"), l("X-Loja", "{{loja}}")];
                        r.regras = vec![Regra { onde: "status".into(), conta: Conta::Igual, alvo: "200".into() }, Regra { onde: "$.itens[0].id".into(), conta: Conta::Existe, alvo: String::new() }];
                    }),
                    request("Criar produto", "POST", "{{base}}/produtos", |r| {
                        r.corpo.modo = Modo::Json;
                        r.corpo.texto = "{\n  \"nome\": \"Moedor manual\",\n  \"preco\": 189.9\n}".into();
                    }),
                    request("Trocar preço", "PATCH", "{{base}}/produtos/48", |r| {
                        r.corpo.modo = Modo::Json;
                        r.corpo.texto = "{ \"preco\": 175 }".into();
                    }),
                    request("Apagar produto", "DELETE", "{{base}}/produtos/48", |_| {}),
                ]),
                No::pasta("Clientes", vec![request("Quem sou eu", "GET", "{{base}}/eu", |r| {
                    r.auth = Auth::nova(TipoDeAuth::Bearer, &[("token", "{{token}}")]);
                })]),
                request("Foto", "GET", "{{base}}/foto", |_| {}),
                request("Página", "GET", "{{base}}/pagina", |_| {}),
                request("Quebrou", "GET", "{{base}}/quebrou", |_| {}),
                request("Tudo aos poucos", "GET", "{{base}}/lento", |_| {}),
            ]);
            loja.grupo_mut().unwrap().variaveis = vec![l("loja", "centro")];
            loja.grupo_mut().unwrap().aberto = true;
            let mut frete = No::collection("Fretes", vec![request("Calcular", "POST", "{{base}}/eco", |r| {
                r.corpo.modo = Modo::Formulario;
                r.corpo.texto = "cep=01000-000&peso=2".into();
            }), request("Etiqueta", "GET", "{{base}}/nada", |_| {})]);
            frete.grupo_mut().unwrap().aberto = false;
            t.collections = vec![loja, frete];
            let senha = Linha::segredo("senha", "segredo-de-mentira");
            t.ambientes = vec![Ambiente::novo("Local", vec![l("base", &base), senha.clone()]), Ambiente::novo("Homologação", vec![l("base", "https://homologacao.loja.test"), senha.clone()]), Ambiente::novo("Produção", vec![l("base", "https://api.loja.test"), senha])];
            t.ativo = Some(t.ambientes[0].id.clone());
            t.globais = vec![l("empresa", "Loja Exemplo")];
            t.servidores = [("Arquivos da loja", "arquivos.loja.test", "ana"), ("Cópia de segurança", "copia.loja.test", "deploy")].map(|(n, h, u)| Perfil { nome: n.into(), host: h.into(), usuario: u.into(), entrar: Entrar::Agente, ..Default::default() }.escrever()).into();
        });
        a.gravar_ja();
        p.assentar(&mut a);
        (a, p)
    }
}
