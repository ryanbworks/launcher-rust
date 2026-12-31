# Arquitetura

O launcher tem dois crates. O `eternal-core` faz tudo que não depende de janela: versões, downloads, Java, mod loaders, contas, abertura do jogo e a lista de mods do servidor. O `eternal-launcher` é a interface, com [egui](https://github.com/emilk/egui) sobre OpenGL.

## Desenvolvimento

No Windows, use o toolchain MSVC. Se o seu padrão for o GNU, coloque `+stable-x86_64-pc-windows-msvc` depois de `cargo`. No Linux basta um compilador de C: X11 ou Wayland e OpenGL são carregados quando o programa abre.

`ETERNAL_DATA_DIR` troca a pasta de dados inteira. Defina enquanto desenvolve, para os testes não tocarem nos seus mundos e contas. Uma pasta `dados` vazia ao lado do programa faz o mesmo, para uso portátil. Sem nenhum dos dois:

| Sistema | Pasta |
| --- | --- |
| Windows | `%APPDATA%\.eternal-launcher` (a mesma do launcher em C++) |
| Linux | `$XDG_DATA_HOME/eternal-launcher` ou `~/.local/share/eternal-launcher` |

Duas ferramentas ajudam nas mudanças:

```sh
# Desenha cada tela em PNG, com dados de exemplo.
# `small` usa a menor janela e `film` guarda os primeiros quadros de cada transição.
# O tempo de desenho de cada tela fica em tempos.txt.
cargo run -p eternal-launcher -- --render-preview telas

# Instala e abre uma versão pelo terminal, por 40 segundos.
ETERNAL_DATA_DIR=/tmp/eternal cargo run -p eternal-core --example play -- 1.21.1 fabric --boost mods --seconds 40
```

## Otimização

Cada instalação pode ter uma das duas, escolhida ao criar ou depois:

| Opção | Onde funciona | O que instala |
| --- | --- | --- |
| OptiFine | Sozinho, com Forge, ou com NeoForge quando o OptiFine pede | A versão mais nova, baixada de optifine.net pelo launcher do próprio jogador. A licença não permite redistribuir, então ele nunca vem junto |
| Sodium | Fabric, Quilt e NeoForge. No Forge entra o Embeddium, onde existe | Sodium e Iris (ou Embeddium e Oculus) com Lithium, FerriteCore, ImmediatelyFast, Entity Culling e ModernFix, os que existirem para a versão, pelo Modrinth |

Com Forge, o OptiFine traz a versão do Forge indicada na página dele. Ele não roda sozinho no Fabric nem no Quilt, e o OptiFabric só está no CurseForge, que exige uma chave, então essa combinação não é oferecida.

A escolha Leve, Equilibrado e Máximo é só dos mods do servidor, que o launcher conhece. As outras instalações recebem 4 GB de memória, ou 6 GB com mods, e nunca mais de 60% do computador.

## Horizon, o Minecraft em Rust

A primeira linha das versões é o [Horizon](https://github.com/horizon-rust/horizon), o jogo refeito em Rust pela comunidade. O `horizon.rs` baixa o launcher oficial dele do GitHub, confere o SHA-256 e o controla por comandos: entrar, instalar, preparar, jogar e atualizar. A assinatura do jogo quem confere é o próprio launcher do Horizon.

- Ele exige uma conta Microsoft que tenha o Java Edition e confere isso toda vez que abre. Nicknames e contas do servidor não funcionam, e o launcher não tenta contornar.
- A conta fica com o Horizon. Por aqui só passa o código para digitar no navegador.
- Tudo fica na pasta da instalação, então remover a instalação leva tudo.
- Por enquanto, só no Windows.

## Contas

| Conta | Onde funciona |
| --- | --- |
| Nickname | Um jogador, rede local e servidores com `online-mode=false` |
| Conta Eternal | O mesmo, mais o Eternal Realms |
| Conta Microsoft | Servidores que conferem a conta com a Mojang |

Dá para ter várias de cada tipo e trocar com um clique. O nickname gera o mesmo UUID offline que o jogo geraria, então os mundos mantêm o inventário, e cada nickname tem o seu.

`account/accounts.json` guarda a lista e qual está em uso. As sessões são protegidas com DPAPI no Windows, e no Linux só o dono lê o arquivo. A sessão da Microsoft se renova quando está para vencer. Remover uma Conta Eternal também encerra a sessão no servidor.

## Skins

A galeria fica na pasta `skins`. Uma skin pode vir de um PNG, do nickname de alguém, do grupo ou do catálogo do servidor. Quem vê depende da conta:

| Conta | Para onde a skin vai | Quem vê |
| --- | --- | --- |
| Conta Eternal | Servidor de contas do grupo | Todos no Eternal Realms |
| Conta Microsoft | Mojang | Todos |
| Nickname | Nenhum lugar: o `local_skin.rs` responde ao jogo neste computador | Só o jogador |

No caso do nickname, o jogo pergunta a um servidor pequeno em `127.0.0.1`, pelo [authlib-injector](https://github.com/yushijinhun/authlib-injector). A chave é criada a cada sessão, porque o jogo recusa skins sem assinatura. O launcher precisa continuar aberto para isso, então ele se esconde em vez de fechar.

## Eternal Realms

- A aba Mods mostra os do jogador ao lado dos do servidor. Os do jogador podem ser desligados, removidos e adicionados. O launcher diferencia pela lista do servidor e por `mods/.eternal-managed-mods`, e nunca mexe nos do jogador.
- Um pedido traz o ranking inteiro, com a última visita de cada um. Só quem está fora dele precisa de um segundo pedido.
- As skins do grupo ficam em `cache/group` e são conferidas de novo depois de seis horas.
- Compartilhar uma captura sempre pede confirmação. O código que permite tirar a foto do ar fica em `state.json`.
- O que o jogador apaga vai para a lixeira do sistema.

## Atualizações

O `update.rs` consulta `launcher/latest.json` quando o launcher abre. O anúncio traz a versão, o tamanho, o SHA-256 e uma assinatura RSA-PSS, conferida com a chave pública que está em `update-key.pem`. O jogador escolhe quando atualizar.

O Windows não deixa um programa trocar o próprio arquivo enquanto roda, então a troca passa por uma cópia dele:

1. O launcher baixa a versão nova em `<programa>.update`, confere, copia a si mesmo como `helper.exe` e fecha.
2. A cópia confere tudo de novo, guarda a versão anterior, coloca a nova no lugar e abre.
3. A versão nova avisa quando a janela aparece. Se ela fechar antes, ou não avisar em 30 segundos, a anterior volta.

`transaction.json` anota cada passo, para uma troca interrompida terminar ou ser desfeita na próxima abertura. Os nomes e o formato são os do launcher em C++, por isso o 3.x consegue passar para este. Uma versão com letras, como `4.1.0-dev`, nunca se atualiza.

`cargo test -p eternal-core --features update-test --test update` faz trocas de verdade em pastas temporárias, com outra chave e um servidor local.

## Quem vem do launcher em C++

A pasta de dados é a mesma, então conta, mods, mundos e capturas continuam no lugar. O `previous.rs` arruma o que falta quando o launcher abre:

- Pastas que ficavam soltas até a 3.2.1 mudam para o lugar atual. Se um jogo estiver aberto, o lugar antigo continua valendo.
- A pasta que o jogador escolheu para o Eternal Realms continua sendo usada. Se ela estiver em um disco desconectado, o launcher avisa em vez de criar outra.
- A memória que o jogador digitou no Eternal Realms vale até ele escolher um perfil de desempenho.
- A 1.8.9 vira uma instalação da estante, na mesma pasta de antes.
- Na primeira vez, a janela abre no lado do Eternal Realms.

## Registros

`logs/launcher-<data>.log` tem um arquivo para cada vez que o launcher abriu. Cada linha traz a hora, o nível e a área: launcher, atualizacao, config, conta, rede, arquivos, preparo, mods, jogo ou tela.

- **Normal** anota cada etapa e todos os problemas. **Detalhado** inclui cada pedido e quanto demorou. **Tudo** inclui cada arquivo.
- Cada jogo aberto ganha o seu `launcher-console-<data>.log`, que começa com a instalação, a versão e quem jogou, e termina com quanto tempo durou.
- **Salvar para enviar** junta os registros, o último erro e uma descrição do computador em um `.zip`. Sessões, tokens e o nome da pasta do usuário são retirados.
- Quando o jogo fecha sozinho, o launcher mostra o código e, se os registros disserem, o motivo.

## Configurações

Ficam em `settings.json`, compartilhado com o launcher em C++, que ignora os nomes que não conhece. Só o que mudou é gravado, e cada mudança vai para o registro. Uma instalação pode ter nome, imagem, tela, memória e argumentos do Java próprios.

## Aparência e movimento

- `theme.rs` guarda as cores. Cada lado tem o seu fundo: musgo para o Minecraft, obsidiana para o Eternal Realms. Um teste confere se todo texto pode ser lido sobre todo fundo.
- `widgets.rs` desenha as formas: bordas retas, cantos cortados em degraus e botões com volume. A fonte é a Archivo.
- `motion.rs` é o único lugar que move as coisas. Os movimentos duram de 70 a 450 ms, dependem do tempo e não dos quadros, podem ser interrompidos e param de pedir quadros quando chegam. Um teste confere se toda tela fica parada.
- As animações desligam nas configurações ou junto com as do Windows.
- A logo é uma chama que nunca apaga, com um bloco no centro. O original é `assets/logo.svg`; o `logo-small.svg`, com o bloco maior, é o que o ícone usa até 32 pixels.
