#![cfg_attr(windows, windows_subsystem = "windows")]
use base::{
    janela::{self, Abertura, Programa},
    sistema::{self, App},
};
use conduit::tela::{Conduit, MARCA};
use egui::vec2;
use std::path::Path;

static APP: App = App { id: "br.com.conduit.Conduit", nome: "Conduit", pasta: "conduit", versao: env!("CARGO_PKG_VERSION"), icone: conduit::ICONE };

const AJUDA: &str = "Conduit, cliente de API com SFTP, tudo no seu computador.

Uso: conduit [ARQUIVO]

  ARQUIVO      importa uma collection do Postman, Insomnia, Bruno, OpenAPI ou HAR,
               ou abre a pasta de um workspace
  --version    mostra a versão
  --help       mostra esta ajuda";

fn main() -> anyhow::Result<()> {
    // O ssh chama este mesmo programa para perguntar a senha. Vem antes de tudo.
    if let Some(r) = conduit::nucleo::sftp::atender_o_ssh() {
        std::process::exit(r);
    }
    sistema::iniciar(&APP);
    let arg = std::env::args_os().nth(1);
    let comando = match arg.as_deref().map(|a| a.to_string_lossy()) {
        Some(a) if a == "--version" || a == "-V" => return dizer(&format!("Conduit {}", APP.versao)),
        Some(a) if a == "--help" || a == "-h" => return dizer(AJUDA),
        Some(_) => format!("abrir {}", std::path::absolute(Path::new(&arg.unwrap()))?.display()),
        None => String::new(),
    };
    if janela::passar_adiante(&comando) {
        return Ok(());
    }
    janela::ouvir();
    janela::abrir(Abertura { app: &APP, marca: MARCA, tamanho: vec2(1320., 840.), minimo: vec2(820., 540.) }, move |ctx| {
        let mut a = Conduit::novo(ctx);
        a.recado(ctx, &comando);
        a
    })
}

fn dizer(t: &str) -> anyhow::Result<()> {
    use std::io::Write;
    // Sem terminal, como num atalho do Windows, não há onde escrever.
    let _ = writeln!(std::io::stdout(), "{t}");
    Ok(())
}
