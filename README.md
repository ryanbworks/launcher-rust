<p align="center">
  <img src="crates/eternal-launcher/assets/logo.svg" width="104" alt="">
</p>

<h1 align="center">Eternal Launcher</h1>

<p align="center">
  <a href="https://github.com/ryanbworks/launcher-rust/actions/workflows/ci.yml"><img src="https://github.com/ryanbworks/launcher-rust/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licen%C3%A7a-MIT-blue" alt="Licença MIT"></a>
</p>

Launcher de Minecraft feito em Rust. Instala e abre qualquer versão do jogo, com ou sem mods, e tem uma área separada para o Eternal Realms, um servidor privado com mods.

É um projeto separado do [launcher que fiz em C++ e Win32](https://github.com/ryanbworks/native-game-launcher), que abria duas versões do jogo. Este foi escrito do zero e tomou o lugar dele no grupo a partir da versão 4.0.

![Tela inicial com as instalações e os mundos recentes](docs/images/minecraft.png)

**[Baixar para Windows](https://github.com/ryanbworks/launcher-rust/releases/latest)**: um executável só, sem instalador.

## O que tem aqui

- **Todas as versões:** lançamentos, snapshots, betas e alphas da lista oficial, com Fabric, Forge, NeoForge ou Quilt, e OptiFine ou Sodium onde existem.
- **Várias contas:** nicknames para jogar offline, contas do servidor e contas Microsoft, cada uma com a sua skin.
- **Mods:** busca no Modrinth, com as dependências, e liga ou desliga cada um. No servidor, os mods do jogador ficam separados dos obrigatórios.
- **Área do servidor:** novidades, ranking, última visita de cada jogador, capturas de tela e galeria de skins.
- **Registros:** um arquivo para cada vez que um jogo abriu, separado por dia, com a versão, quem jogou e como terminou.

<table>
  <tr>
    <td width="50%"><img src="docs/images/versions.png" alt="Lista de versões com a escolha de mods e otimização"></td>
    <td width="50%"><img src="docs/images/eternal-realms.png" alt="Área do Eternal Realms com novidades e ranking"></td>
  </tr>
</table>

Os jogadores dos prints são fictícios.

## Como funciona

```mermaid
flowchart LR
  subgraph launcher["eternal-launcher"]
    telas["Telas<br/>egui e OpenGL"]
  end
  subgraph core["eternal-core"]
    instala["Versões, Java,<br/>mod loaders e mods"]
    contas["Contas e skins"]
    abre["Abertura do jogo<br/>e registros"]
  end
  telas -->|threads| instala & contas & abre
  instala --> fontes["Mojang, Modrinth,<br/>Fabric, Forge..."]
  contas --> login["Microsoft e<br/>servidor de contas"]
  abre --> jogo(["Minecraft"])
```

O `eternal-core` não sabe que existe uma janela: baixa, confere, instala e abre. O `eternal-launcher` só desenha e pede. Por isso o núcleo é testado sem abrir a interface, e a interface sem abrir o Minecraft.

## Algumas decisões

- **Tudo que é baixado passa por conferência** de SHA-1 ou SHA-256 quando a fonte informa, e só entra no lugar depois de completo. Se a internet cair no meio, não sobra arquivo pela metade.
- **A interface é desenhada do zero** sobre a egui: formas, botões e animações próprios. As animações dependem do tempo, não dos quadros, e param de gastar processador quando terminam.
- **A sessão das contas é protegida** com DPAPI no Windows, e no Linux só o dono do arquivo lê. Senhas e tokens não vão para os registros.
- **Skin no modo offline:** um servidor em `127.0.0.1`, que só existe com o jogo aberto, responde a skin escolhida com uma assinatura criada na hora.
- **Atualização assinada e com volta:** o launcher só instala o que a chave do projeto assinou. Se a versão nova não mostrar a janela em 30 segundos, a anterior volta sozinha.
- **Poucos pedidos ao servidor:** uma resposta traz o ranking inteiro, e as skins ficam guardadas por seis horas.

O resto está em [docs/arquitetura.md](docs/arquitetura.md).

## Estrutura

| Caminho | Conteúdo |
| --- | --- |
| `crates/eternal-core` | Versões, downloads, contas, skins, mods, registros e abertura do jogo |
| `crates/eternal-core/examples/play.rs` | Instala e abre uma versão pelo terminal |
| `crates/eternal-launcher` | Janela, telas, tema e animações |
| `docs` | Arquitetura e imagens |

A parte do servidor (ranking, galeria e lista de mods) é em Python e fica no [repositório do launcher em C++](https://github.com/ryanbworks/native-game-launcher/tree/master/server).

## Rodar localmente

Precisa do [Rust](https://rustup.rs) 1.89 ou mais novo. No Windows, com as ferramentas de C++ do Visual Studio.

```sh
cargo run --release -p eternal-launcher
```

Para testar sem mexer nos seus mundos e contas, aponte `ETERNAL_DATA_DIR` para outra pasta antes de abrir.

## Testes

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

São mais de 100, e cobrem de contas e downloads até a interface: os testes abrem uma janela sem tela, clicam e conferem o que aparece. Um deles garante que todo texto tenha contraste suficiente, e outro que toda animação chega ao fim.

O CI roda tudo no Windows e no Linux, e desenha cada tela em PNG para achar as que quebram. No Windows ele também faz atualizações de verdade, incluindo as que dão errado: uma versão que fecha, uma que trava, um arquivo trocado no caminho e uma assinatura de outra chave.

## O que falta

- Testar no uso diário no Linux. Por enquanto, lá ele só é compilado e testado pelo CI.
- Testar o login da Microsoft e o [Horizon](https://github.com/horizon-rust/horizon), o Minecraft refeito em Rust, com contas de verdade.
- Trazer do launcher em C++ as conquistas e o ícone na bandeja.

## Licença

[MIT](LICENSE). Minecraft é marca da Mojang Studios. Este projeto não tem ligação com a Mojang nem com a Microsoft.
