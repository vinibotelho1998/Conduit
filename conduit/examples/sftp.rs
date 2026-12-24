//! Conecta num servidor e faz o que vier na entrada, uma ordem em JSON por linha. Só para conferir.
use base::processo::Parar;
use conduit::nucleo::sftp::{self, Conexao, Entrar, Pergunta, Perfil};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    path::Path,
};

fn main() {
    if let Some(c) = sftp::atender_o_ssh() {
        std::process::exit(c);
    }
    let mut con: Option<Conexao> = None;
    for l in std::io::stdin().lock().lines() {
        let v: Value = serde_json::from_str(&l.unwrap()).unwrap();
        let t = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let parar = Parar::default();
        let erro = |e: anyhow::Error| json!({"erro": format!("{e:#}")});
        let r = match t("faz").as_str() {
            "abrir" => {
                let mut p = Perfil { host: t("host"), porta: v["porta"].as_u64().unwrap_or(22) as u16, usuario: t("usuario"), chave: t("chave"), antigo: v["antigo"] == true, ..Default::default() };
                p.entrar = Entrar::TODOS.into_iter().find(|e| e.chave() == t("entrar")).unwrap_or_default();
                let mut perguntas = Vec::new();
                let mut respostas = v["respostas"].as_array().cloned().unwrap_or_default().into_iter();
                let mut perguntar = |q: Pergunta| {
                    perguntas.push(format!("{q:?}"));
                    respostas.next().and_then(|r| r.as_str().map(str::to_owned))
                };
                if v["cancelar"] == true {
                    let p = parar.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(400));
                        p.agora();
                    });
                }
                let antes = std::time::Instant::now();
                let r = Conexao::abrir(&p, Path::new(&t("conhecidos")), (&t("senha"), &t("frase")), v["confiar"].as_str(), &mut perguntar, &parar);
                let ms = antes.elapsed().as_millis() as u64;
                match r {
                    Ok(c) => {
                        let f = c.ficha();
                        let inicio = c.inicio(&t("raiz"));
                        con = Some(c);
                        json!({"ok": true, "ms": ms, "perguntas": perguntas, "digital": f.digital, "programa": f.programa, "como": f.como, "inicio": inicio})
                    }
                    Err(e) => json!({"erro": e.to_string(), "falha": format!("{e:?}"), "ms": ms, "perguntas": perguntas}),
                }
            }
            faz => {
                let c = con.as_ref().unwrap();
                match faz {
                    "listar" => c.listar(&t("c")).map(|v| json!(v.iter().map(|e| json!([sftp::mostrar(&e.nome), e.pasta(), e.atributos.tamanho, e.permissoes(), e.dono])).collect::<Vec<_>>())),
                    "baixar" => c.baixar(&t("c"), Path::new(&t("local")), &parar, &mut |_| {}).map(|()| json!(true)),
                    "enviar" => c.enviar(Path::new(&t("local")), &t("c"), &parar, &mut |_| {}).map(|()| json!(true)),
                    "apagar" => c.listar(sftp::pai(&t("c"))).and_then(|l| c.apagar(l.iter().find(|e| e.caminho == t("c")).unwrap(), &parar, &mut |_| {})).map(|()| json!(true)),
                    "pasta" => c.criar_pasta(&t("c")).map(|()| json!(true)),
                    "renomear" => c.renomear(&t("c"), &t("para")).map(|()| json!(true)),
                    "aberta" => Ok(json!(c.aberta())),
                    _ => panic!("{faz}"),
                }
                .unwrap_or_else(erro)
            }
        };
        println!("{r}");
        std::io::stdout().flush().unwrap();
    }
}
