//! A tela de arquivos contra um sshd de verdade, local e descartável, com chaves próprias.
#![cfg(target_os = "linux")]
mod comum;
use base::prova::Prova;
use comum::Cena;
use conduit::{
    nucleo::sftp::{Entrar, Perfil},
    tela::{Conduit, Vista, abas::Conteudo},
};
use egui::{Key, Modifiers};
use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

struct Sshd {
    filho: Child,
    porta: u16,
    pasta: PathBuf,
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.filho.kill();
        let _ = self.filho.wait();
    }
}

impl Sshd {
    /// Nada, quando não há sshd na máquina.
    fn novo(raiz: &Path) -> Option<Self> {
        let sshd = ["/usr/bin/sshd", "/usr/sbin/sshd"].into_iter().find(|p| Path::new(p).is_file())?;
        let d = raiz.join("sshd");
        fs::create_dir_all(d.join("la")).unwrap();
        for k in ["host", "chave"] {
            assert!(Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(d.join(k)).status().unwrap().success());
        }
        fs::copy(d.join("chave.pub"), d.join("autorizadas")).unwrap();
        let porta = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let x = d.display();
        fs::write(d.join("conf"), format!("Port {porta}\nListenAddress 127.0.0.1\nHostKey {x}/host\nAuthorizedKeysFile {x}/autorizadas\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nPidFile none\nSubsystem sftp internal-sftp\n")).unwrap();
        let filho = Command::new(sshd).args(["-D", "-e", "-f"]).arg(d.join("conf")).stderr(Stdio::null()).spawn().unwrap();
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", porta)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(Self { filho, porta, pasta: d })
    }
}

struct Uso {
    a: Conduit,
    p: Prova,
    la: PathBuf,
    _sshd: Sshd,
    cena: Cena,
}

impl Uso {
    fn novo(escuro: bool) -> Option<Self> {
        // SAFETY: cada teste roda no próprio processo, e isto vem antes de qualquer outra linha.
        unsafe { std::env::set_var("CONDUIT_PROGRAMA", env!("CARGO_BIN_EXE_conduit")) };
        let cena = Cena::nova();
        let sshd = Sshd::novo(&cena.raiz)?;
        let la = sshd.pasta.join("la");
        for p in ["fotos", "registros", ".escondida"] {
            fs::create_dir(la.join(p)).unwrap();
        }
        for (n, t) in [("leia-me.md", "# Servidor\n\nArquivos da loja.\n"), ("config.toml", "porta = 80\n"), ("nota 2.txt", "b"), ("nota 10.txt", "c"), ("fotos/a.png", "png"), ("fotos/b.png", "png2")] {
            fs::write(la.join(n), t).unwrap();
        }
        fs::write(la.join("copia.tar"), vec![7u8; 3_000_000]).unwrap();
        std::os::unix::fs::symlink("fotos", la.join("album")).unwrap();
        let (mut a, p) = cena.app((1320., 840.), escuro);
        let usuario = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap().trim().to_owned();
        let perfil = Perfil { nome: "Teste".into(), host: "127.0.0.1".into(), porta: sshd.porta, usuario, entrar: Entrar::Chave, chave: sshd.pasta.join("chave").display().to_string(), raiz: la.display().to_string(), ..Default::default() };
        a.mudar(|t| t.servidores.insert(0, perfil.escrever()));
        a.vista = Vista::Servidores;
        let mut u = Self { a, p, la, _sshd: sshd, cena };
        u.p.assentar(&mut u.a);
        Some(u)
    }
    fn quieto(&mut self) {
        for _ in 0..20 {
            self.p.quadro(&mut self.a);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.p.esperar(&mut self.a, "as tarefas acabarem", |a, _| a.tarefas.abertas() == 0 && a.transferencias.andando() == 0);
        self.p.assentar(&mut self.a);
    }
    fn clicar(&mut self, nome: &str) {
        self.p.clicar(&mut self.a, nome);
        self.quieto();
    }
    fn menu(&mut self, em: &str, item: &str) {
        self.p.menu(&mut self.a, em);
        self.clicar(item);
    }
    fn foto(&mut self, nome: &str) {
        if let Some(d) = std::env::var_os("CONDUIT_FOTOS") {
            self.p.foto(&mut self.a, Path::new(&d).join(format!("{nome}.png")));
        }
    }
    fn conectar(&mut self) {
        self.p.clicar(&mut self.a, "Teste");
        self.p.esperar(&mut self.a, "pergunta de confiança", |_, p| p.tem("Primeira vez neste servidor"));
        self.p.assentar(&mut self.a);
        self.foto("sftp-confiar");
        self.p.clicar(&mut self.a, "Confiar");
        self.p.esperar(&mut self.a, "lista", |_, p| p.tem("leia-me.md"));
        self.quieto();
    }
    fn duas_vezes(&mut self, nome: &str) {
        self.p.duas_vezes(&mut self.a, nome);
        self.quieto();
    }
    fn pasta(&self) -> String {
        self.a.abas.iter().find_map(|a| if let Conteudo::Arquivos(t) = &a.c { Some(t.pasta.clone()) } else { None }).unwrap()
    }
}

#[test]
fn navega_envia_edita_e_apaga() {
    let Some(mut u) = Uso::novo(true) else { return };
    u.conectar();
    assert!(!u.p.tem(".escondida"));
    u.foto("sftp-lista");
    u.duas_vezes("fotos");
    assert_eq!(u.pasta(), u.la.join("fotos").display().to_string());
    assert!(u.p.tem("a.png"));
    u.clicar("Pasta de cima");
    // Envia uma pasta com subpasta.
    let vai = u.cena.raiz.join("vai");
    fs::create_dir_all(vai.join("dentro")).unwrap();
    fs::write(vai.join("dentro/x.txt"), "xis").unwrap();
    fs::write(vai.join("y.txt"), "ípsilon").unwrap();
    assert!(u.a.soltar_no_servidor(std::slice::from_ref(&vai)));
    u.quieto();
    assert_eq!(fs::read_to_string(u.la.join("vai/dentro/x.txt")).unwrap(), "xis");
    assert!(u.p.tem("vai"));
    // De novo, com o nome já lá, pergunta.
    assert!(u.a.soltar_no_servidor(&[vai]));
    u.quieto();
    assert!(u.p.tem("Já existe no servidor"));
    u.clicar("Manter os dois");
    u.clicar("Enviar");
    assert!(u.la.join("vai (2)/y.txt").is_file());
    // Edita um arquivo de texto.
    u.duas_vezes("config.toml");
    u.foto("sftp-editar");
    u.p.preencher(&mut u.a, "Conteúdo do arquivo", "porta = 8080\n");
    u.p.tecla(&mut u.a, Modifiers::COMMAND, Key::S);
    u.quieto();
    assert_eq!(fs::read_to_string(u.la.join("config.toml")).unwrap(), "porta = 8080\n");
    // Alguém mexe lá, e gravar avisa em vez de passar por cima.
    fs::write(u.la.join("config.toml"), "porta = 9999 # outro\n").unwrap();
    u.p.preencher(&mut u.a, "Conteúdo do arquivo", "porta = 1\n");
    u.clicar("Gravar no servidor");
    assert!(u.p.tem("mudou no servidor"), "{}", u.p.lista());
    assert_eq!(fs::read_to_string(u.la.join("config.toml")).unwrap(), "porta = 9999 # outro\n");
    u.clicar("Gravar por cima");
    assert_eq!(fs::read_to_string(u.la.join("config.toml")).unwrap(), "porta = 1\n");
    u.clicar("Fechar");
    // Renomeia e apaga.
    u.menu("nota 2.txt", "Renomear");
    u.p.preencher(&mut u.a, "Nome", "nota três.txt");
    u.clicar("Renomear");
    assert!(u.la.join("nota três.txt").is_file());
    u.menu("vai (2)", "Apagar");
    u.clicar("Apagar");
    assert!(!u.la.join("vai (2)").exists() && u.la.join("vai").is_dir());
}

#[test]
fn fotos() {
    let escuro = std::env::var("CONDUIT_QUAIS").as_deref() != Ok("claro");
    let Some(mut u) = Uso::novo(escuro) else { return };
    u.conectar();
    u.clicar("config.toml");
    u.p.clicar_com(&mut u.a, "copia.tar", Modifiers::COMMAND);
    u.quieto();
    let escolhidas = u.a.abas.iter().find_map(|a| if let Conteudo::Arquivos(t) = &a.c { Some(t.escolhidas.len()) } else { None });
    assert_eq!(escolhidas, Some(2));
    u.foto("sftp-escolhidos");
    u.a.vista = Vista::Requests;
    u.p.menu(&mut u.a, "fotos");
    u.foto("sftp-menu");
}
