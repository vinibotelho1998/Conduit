# Conduit

Testa e conversa com APIs, com SFTP junto. Versão 2.0.0, feita em Rust, para Linux e Windows.

- Pedidos HTTP em abas, com ambientes, histórico, comparação e execução em sequência.
- Importa coleções do Postman, Insomnia, Bruno, OpenAPI e HAR.
- Arquivos em servidores por SFTP, na mesma janela.
- Tudo fica no seu computador.

## Instalar no Linux

Precisa do Rust estável, de um compilador C, do `pkg-config` e da biblioteca de desenvolvimento do D-Bus.

```bash
cargo fetch --locked
ferramentas/instalar.sh conduit
```

Instala só para o seu usuário, com atalho no menu e na área de trabalho. Para tirar: `ferramentas/instalar.sh conduit --tirar`.
Opcionais, cada um liga uma parte do programa: `ssh`.

## Instalar no Windows

O pacote é montado no Linux, com o MinGW e o alvo `x86_64-pc-windows-gnu` do Rust.

```bash
cargo fetch --locked
ferramentas/pacote-windows.sh conduit
```

Copie a pasta `pacotes/Conduit para Windows` para o computador e abra o `Instalar.cmd`. Essa versão foi provada no Wine.

## Linha de comando

```text
Uso: conduit [ARQUIVO]

  ARQUIVO      importa uma collection do Postman, Insomnia, Bruno, OpenAPI ou HAR,
               ou abre a pasta de um workspace
  --version    mostra a versão
  --help       mostra esta ajuda
```

## Testes

```bash
ferramentas/testar.sh conduit
```

## Pastas

- `base`: cores, letras, ícones, peças e parte de sistema comuns aos apps.
- `conduit`: o programa.
- `ferramentas`: instalar, testar e montar os pacotes.
- `legado`: a versão anterior inteira, com o leia-me dela.

## Versão anterior

O código de antes continua em `legado/`. No computador, esta versão guarda os dados em lugar próprio.
Os instaladores publicados em Releases ainda são da versão anterior.

## Licença

MIT, no arquivo `LICENSE`. As letras Geist têm a licença OFL, ao lado delas em `base/recursos/fontes`.
