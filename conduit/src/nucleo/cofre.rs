//! O cofre de segredos de um workspace, no mesmo formato do Conduit 1.
//!
//! Uma chave sorteada a cada gravação cifra o conteúdo em AES-256-GCM, e essa chave vai no
//! próprio arquivo, protegida pela conta de quem usa: no Windows pelo DPAPI, no Linux por uma
//! chave que mora fora dos workspaces, em `~/.config/conduit/vault.key`.
#[cfg(unix)]
use anyhow::ensure;
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Entra na cifra. Trocar este valor tornaria ilegível todo cofre já gravado.
const ENTROPIA: &[u8] = b"dbxwire-vault-v1";
const PROVEDOR: &str = if cfg!(windows) { "dpapi" } else { "linux-account-key-v1" };

/// Uma gravação por vez neste processo: o envio guarda token enquanto a tela salva o workspace.
static VEZ: Mutex<()> = Mutex::new(());

pub type Segredos = BTreeMap<String, String>;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    schema_version: u32,
    provider: String,
    wrapped_key: String,
    nonce: String,
    ciphertext: String,
}

#[derive(Clone, Debug)]
pub struct Cofre {
    arquivo: PathBuf,
    conta: PathBuf,
}

/// Por que o cofre não abriu.
#[derive(Debug)]
pub enum Fechado {
    /// Está inteiro, mas é de outra conta ou de outro sistema. Não se grava por cima.
    DeOutro(String),
    /// Não dá para ler. Gravar por cima guarda uma cópia antes.
    Estragado(String),
}

impl std::fmt::Display for Fechado {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DeOutro(t) => write!(f, "O cofre é de outra conta ou de outro computador. {t}"),
            Self::Estragado(t) => write!(f, "Não consegui ler o cofre. {t}"),
        }
    }
}

pub fn da_variavel(dono: &str, nome: &str) -> String {
    format!("env:{dono}:{nome}")
}

impl Cofre {
    /// `conta` é a pasta onde fica a chave da conta no Linux.
    pub fn novo(workspace: &Path, conta: &Path) -> Self {
        Self { arquivo: workspace.join(".secrets/vault.dbx"), conta: conta.join("vault.key") }
    }

    pub fn ler(&self) -> std::result::Result<Segredos, Fechado> {
        let texto = match fs::read(&self.arquivo) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Segredos::new()),
            Err(e) => return Err(Fechado::Estragado(e.to_string())),
        };
        let ruim = |e: anyhow::Error| Fechado::Estragado(format!("{e:#}"));
        let e: Envelope = serde_json::from_slice(&texto).map_err(|e| ruim(e.into()))?;
        if e.schema_version != 1 {
            return Err(Fechado::DeOutro("Ele foi gravado por uma versão mais nova.".into()));
        }
        if e.provider != PROVEDOR {
            return Err(Fechado::DeOutro("Abra na conta de origem.".into()));
        }
        let b = |t: &str| B64.decode(t).map_err(|e| ruim(e.into()));
        let embrulhada = b(&e.wrapped_key)?;
        let inteira = cfg!(unix) && embrulhada.len() == 12 + 32 + 16;
        let chave = self.desproteger(&embrulhada).map_err(|e| if inteira { Fechado::DeOutro(format!("{e:#}")) } else { ruim(e) })?;
        let claro = abrir(&chave, &b(&e.nonce)?, b(&e.ciphertext)?).map_err(ruim)?;
        serde_json::from_slice(&claro).map_err(|e| ruim(e.into()))
    }

    /// Lê o que está no disco agora, muda e grava. Devolve se algo mudou.
    pub fn mudar(&self, f: impl FnOnce(&mut Segredos)) -> Result<bool> {
        let _vez = VEZ.lock().unwrap_or_else(|e| e.into_inner());
        let pasta = self.arquivo.parent().context("cofre sem pasta")?;
        criar_so_minha(pasta)?;
        let _trava = Trava::nova(&pasta.join(".lock"))?;
        let (antes, estragado) = match self.ler() {
            Ok(s) => (s, false),
            Err(e @ Fechado::DeOutro(_)) => bail!("{e}"),
            Err(Fechado::Estragado(_)) => (Segredos::new(), true),
        };
        let mut agora = antes.clone();
        f(&mut agora);
        agora.retain(|_, v| !v.is_empty());
        if agora == antes {
            return Ok(false);
        }
        if estragado {
            let copia = self.arquivo.with_file_name(format!("vault.dbx.ilegivel-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
            fs::copy(&self.arquivo, copia)?;
        }
        let chave = sorteados::<32>()?;
        let nonce = sorteados::<12>()?;
        let e = Envelope {
            schema_version: 1,
            provider: PROVEDOR.into(),
            wrapped_key: B64.encode(self.proteger(&chave)?),
            nonce: B64.encode(nonce),
            ciphertext: B64.encode(fechar(&chave, nonce, serde_json::to_vec(&agora)?)?),
        };
        base::dados::gravar_bytes(&self.arquivo, &serde_json::to_vec_pretty(&e)?)?;
        Ok(true)
    }

    #[cfg(unix)]
    fn proteger(&self, chave: &[u8]) -> Result<Vec<u8>> {
        let nonce = sorteados::<12>()?;
        let mut v = nonce.to_vec();
        v.extend(fechar(&self.chave_da_conta(true)?, nonce, chave.to_vec())?);
        Ok(v)
    }

    #[cfg(unix)]
    fn desproteger(&self, v: &[u8]) -> Result<Vec<u8>> {
        ensure!(v.len() > 12, "chave curta demais");
        abrir(&self.chave_da_conta(false)?, &v[..12], v[12..].to_vec())
    }

    #[cfg(unix)]
    fn chave_da_conta(&self, criar: bool) -> Result<Vec<u8>> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
        if criar && !self.conta.exists() {
            let pasta = self.conta.parent().context("chave sem pasta")?;
            criar_so_minha(pasta)?;
            // Escreve ao lado e liga de uma vez. Se outra janela chegou antes, vale a dela.
            let novo = pasta.join(format!(".vault.{}", super::modelo::sorteio(6)));
            let feito = (|| {
                let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&novo)?;
                std::io::Write::write_all(&mut f, &sorteados::<32>()?)?;
                f.sync_all()?;
                match fs::hard_link(&novo, &self.conta) {
                    Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e.into()),
                    _ => anyhow::Ok(()),
                }
            })();
            let _ = fs::remove_file(&novo);
            feito?;
        }
        let nome = self.conta.display();
        let m = fs::symlink_metadata(&self.conta).with_context(|| format!("Falta a chave {nome}."))?;
        // SAFETY: geteuid não tem como falhar.
        let eu = unsafe { libc::geteuid() };
        ensure!(m.is_file() && m.uid() == eu && m.permissions().mode() & 0o077 == 0, "A chave {nome} precisa ser só sua, com permissão 0600.");
        let v = fs::read(&self.conta)?;
        ensure!(v.len() == 32, "A chave {nome} não tem o tamanho certo.");
        Ok(v)
    }

    #[cfg(windows)]
    fn proteger(&self, chave: &[u8]) -> Result<Vec<u8>> {
        dpapi(chave, true)
    }

    #[cfg(windows)]
    fn desproteger(&self, v: &[u8]) -> Result<Vec<u8>> {
        let _ = &self.conta;
        dpapi(v, false)
    }
}

#[cfg(windows)]
fn dpapi(dados: &[u8], fechar: bool) -> Result<Vec<u8>> {
    use windows::Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData},
    };
    let bloco = |v: &[u8]| CRYPT_INTEGER_BLOB { cbData: v.len() as u32, pbData: v.as_ptr().cast_mut() };
    let (entrada, extra) = (bloco(dados), bloco(ENTROPIA));
    let mut saida = CRYPT_INTEGER_BLOB::default();
    // SAFETY: os blocos apontam para fatias vivas durante a chamada, e a saída é liberada depois
    // de copiada.
    unsafe {
        if fechar {
            CryptProtectData(&entrada, None, Some(&extra), None, None, 0, &mut saida)?;
        } else {
            CryptUnprotectData(&entrada, None, Some(&extra), None, None, 0, &mut saida)?;
        }
        let v = std::slice::from_raw_parts(saida.pbData, saida.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(saida.pbData.cast())));
        Ok(v)
    }
}

fn sorteados<const N: usize>() -> Result<[u8; N]> {
    let mut v = [0; N];
    SystemRandom::new().fill(&mut v).map_err(|_| anyhow::anyhow!("o sistema não sorteou"))?;
    Ok(v)
}

fn chave_de(chave: &[u8]) -> Result<LessSafeKey> {
    Ok(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, chave).map_err(|_| anyhow::anyhow!("chave inválida"))?))
}

fn fechar(chave: &[u8], nonce: [u8; 12], mut claro: Vec<u8>) -> Result<Vec<u8>> {
    chave_de(chave)?.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(ENTROPIA), &mut claro).map_err(|_| anyhow::anyhow!("a cifra falhou"))?;
    Ok(claro)
}

fn abrir(chave: &[u8], nonce: &[u8], mut fechado: Vec<u8>) -> Result<Vec<u8>> {
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| anyhow::anyhow!("nonce inválido"))?;
    let n = chave_de(chave)?.open_in_place(nonce, Aad::from(ENTROPIA), &mut fechado).map_err(|_| anyhow::anyhow!("a chave não abre este conteúdo"))?.len();
    fechado.truncate(n);
    Ok(fechado)
}

pub fn criar_so_minha(pasta: &Path) -> Result<()> {
    if !pasta.is_dir() {
        let mut b = fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(pasta).with_context(|| format!("Não consegui criar {}", pasta.display()))?;
    }
    Ok(())
}

/// Trava entre processos, para o Conduit antigo e o novo poderem estar abertos juntos.
struct Trava(#[allow(dead_code)] fs::File);

impl Trava {
    fn nova(p: &Path) -> Result<Self> {
        let f = fs::OpenOptions::new().append(true).create(true).open(p)?;
        f.lock()?;
        Ok(Self(f))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn guarda_e_devolve() {
        let p = std::env::temp_dir().join(format!("conduit-cofre-{}", std::process::id()));
        let c = Cofre::novo(&p.join("ws"), &p.join("conta"));
        assert!(c.ler().unwrap().is_empty());
        assert!(c.mudar(|s| drop(s.insert("env:a:token".into(), "segredo é este".into()))).unwrap());
        assert!(!c.mudar(|_| {}).unwrap());
        assert_eq!(c.ler().unwrap()["env:a:token"], "segredo é este");
        let cru = fs::read_to_string(&c.arquivo).unwrap();
        assert!(!cru.contains("segredo") && !cru.contains("token"), "{cru}");
        // Chave da conta trocada: não abre nem deixa gravar por cima.
        let velha = fs::read(&c.conta).ok();
        if let Some(velha) = velha {
            fs::write(&c.conta, [7u8; 32]).unwrap();
            assert!(matches!(c.ler(), Err(Fechado::DeOutro(_))));
            assert!(c.mudar(|s| s.clear()).is_err());
            fs::write(&c.conta, velha).unwrap();
        }
        // Estragado: guarda uma cópia e recomeça.
        fs::write(&c.arquivo, "nada").unwrap();
        assert!(matches!(c.ler(), Err(Fechado::Estragado(_))));
        c.mudar(|s| drop(s.insert("b".into(), "c".into()))).unwrap();
        assert_eq!(c.ler().unwrap().len(), 1);
        assert!(fs::read_dir(p.join("ws/.secrets")).unwrap().flatten().any(|f| f.file_name().to_string_lossy().contains("ilegivel")));
        fs::remove_dir_all(&p).unwrap();
    }
}
