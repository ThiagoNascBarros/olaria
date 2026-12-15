# Olaria

IDE para C# e .NET feita para Linux, inspirada na experiência do Visual Studio 2026.

> Olaria é a oficina onde se molda o barro, a cor de destaque da interface.

![Editor da Olaria no tema escuro, com um projeto de console aberto](docs/imagens/editor-escuro.png)

## Progresso

<!-- Ao concluir uma etapa: troque o bloco dela para 🟩, o da próxima para 🟧 e ajuste a contagem, a etapa atual e a tabela. -->

### 🟩🟩🟩🟩🟧 ┃ ⬜⬜⬜⬜

**4 de 9 etapas concluídas** · 🟩 concluída · 🟧 em andamento · ⬜ pendente

**Etapa atual: 4. Depuração.** A próxima entrega depura com pontos de interrupção, passo a passo, variáveis e pilha de chamadas.

| Etapa | Entrega | Situação |
|---|---|---|
| 0. Fundação | Janela, painéis encaixáveis, temas claro e escuro | 🟩 Concluída |
| 1. Editor e solução | Criar projeto de console, abrir `.sln`/`.slnx`, editar, salvar e buscar em arquivos | 🟩 Concluída |
| 2. Inteligência C# | Completar, navegar, diagnosticar e refatorar | 🟩 Concluída |
| 3. Compilar e executar | Build, lista de erros, NuGet, perfis de execução | 🟩 Concluída |
| **4. Depuração** | Breakpoints, passo a passo, variáveis, pilha | 🟧 Em andamento |
| 5. Testes | Explorador de testes, cobertura | ⬜ Pendente |
| 6. Git | Alterações, histórico, branches, conflitos | ⬜ Pendente |
| 7. Web | Razor, arquivos `.http`, Hot Reload | ⬜ Pendente |
| 8. IA e extensões | Assistente, MCP, API de extensões | ⬜ Pendente |

As etapas 0 a 4, antes da divisória, formam a primeira versão utilizável.

## Como executar

Precisa de uma sessão Wayland com driver Vulkan, do [Rust](https://rustup.rs) e do
[.NET SDK 10](https://learn.microsoft.com/dotnet/core/install/linux). No Ubuntu:

```bash
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libfontconfig-dev
```

```bash
cargo run --release
```

A primeira compilação demora, porque inclui o framework de interface. O `rustup` baixa sozinho a
versão do Rust que o projeto usa. Para abrir algo direto: `cargo run --release -- caminho/Loja.slnx`.

O suporte a C# vem do servidor oficial [Roslyn](https://github.com/dotnet/roslyn) (MIT). Ao abrir a
primeira solução, a Olaria o baixa do NuGet para `~/.local/share/olaria/tools`.

## Desenvolvimento

| Pasta | Conteúdo |
|---|---|
| `crates/olaria-core` | Backend: projetos, soluções, documentos e preferências. Não conhece a interface |
| `crates/olaria/src/views` | Telas: mostram os dados que recebem e emitem eventos |
| `crates/olaria/src/workspace.rs` | Conexão: leva os eventos das telas ao backend |

```bash
cargo test --workspace
```

Os testes de `crates/olaria/tests` abrem a janela inteira sem precisar de tela. Para salvar uma
imagem de cada passo:

```bash
OLARIA_SHOTS=/tmp/olaria cargo test -p olaria --test flow
```

O teste que usa o .NET de verdade só roda com `cargo test -- --include-ignored`.

## Branches

O projeto segue o gitflow:

- `main`: somente versões lançadas, marcadas com tag
- `develop`: integração, e base das novas funcionalidades
- `feature/<nome>`: sai de `develop` e volta para `develop`
- `release/<versão>`: sai de `develop` e vai para `main` e `develop`
- `hotfix/<versão>`: sai de `main` e vai para `main` e `develop`

## Origem

A Olaria é uma implementação independente, baseada em documentação pública e no
comportamento observável. Não contém código nem recursos visuais do Visual Studio, e
não tem vínculo com a Microsoft ou a Anthropic. Visual Studio é marca da Microsoft.

A interface usa o [GPUI Kit](https://github.com/longbridge/gpui-kit) (Apache-2.0), os ícones
[Fluent](https://github.com/microsoft/fluentui-system-icons) (MIT) e as fontes Inter e Cascadia Code
(OFL). As licenças estão ao lado dos arquivos em `crates/olaria/assets`.
