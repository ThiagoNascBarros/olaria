<p align="center">
  <img src="docs/imagens/icone.png" alt="Ícone da Olaria: um pote de barro com duas faixas creme" width="128">
</p>

<h1 align="center">Olaria</h1>

<p align="center">
  <strong>IDE nativa para C# e .NET feita para Linux</strong><br>
  Escrita em Rust, com Wayland e Vulkan, inspirada na experiência do Visual Studio 2026.
</p>

<p align="center">
  <a href="https://github.com/ThiagoNascBarros/olaria/releases/latest">Baixar</a> ·
  <a href="#progresso">Progresso</a> ·
  <a href="#como-instalar">Como instalar</a> ·
  <a href="README.md">Read in English</a>
</p>

---

> Olaria é a oficina onde se molda o barro. Por isso o ícone é um pote de barro, e o barro é a
> cor de destaque da interface.

![Editor da Olaria no tema escuro, com um projeto de console aberto](docs/imagens/editor-escuro.png)

## Progresso

<!-- Ao concluir uma etapa: troque o bloco dela para 🟩, o da próxima para 🟧 e ajuste a contagem, a etapa atual e a tabela. -->

### 🟩🟩🟩🟩🟩 ┃ 🟩🟩🟩🟩⬜

**9 de 10 etapas concluídas** · 🟩 concluída · 🟧 em andamento · ⬜ pendente

**As etapas da primeira versão estão concluídas**, e a 8 veio do uso dela. A próxima é a 9. IA e extensões.

| Etapa | Entrega | Situação |
|---|---|---|
| 0. Fundação | Janela, painéis encaixáveis, temas claro e escuro | 🟩 Concluída |
| 1. Editor e solução | Criar projeto de console, abrir `.sln`/`.slnx`, editar, salvar e buscar em arquivos | 🟩 Concluída |
| 2. Inteligência C# | Completar, navegar, diagnosticar e refatorar | 🟩 Concluída |
| 3. Compilar e executar | Build, lista de erros, NuGet, perfis de execução | 🟩 Concluída |
| 4. Depuração | Breakpoints, passo a passo, variáveis, pilha | 🟩 Concluída |
| 5. Testes | Encontrar, executar e depurar testes | 🟩 Concluída |
| 6. Git | Alterações, histórico, branches, conflitos | 🟩 Concluída |
| 7. Web | Arquivos `.http`, Hot Reload, cores em páginas web | 🟩 Concluída |
| 8. Conforto no dia a dia | Salvamento automático, escala e zoom, terminal do Linux, menus com ícones | 🟩 Concluída |
| 9. IA e extensões | Assistente, MCP, API de extensões | ⬜ Pendente |

As etapas 0 a 7 formam a primeira versão.

## Como instalar

Baixe o `.deb` da [última versão](https://github.com/ThiagoNascBarros/olaria/releases/latest) e, na
pasta em que ele ficou:

```bash
sudo apt install ./olaria_*_amd64.deb
```

Precisa de uma sessão Wayland com driver Vulkan, em Ubuntu 24.04, Debian 13 ou mais novos, e do
[.NET SDK 10](https://learn.microsoft.com/dotnet/core/install/linux). O que muda em cada versão está
no [CHANGELOG](CHANGELOG.md).

Na primeira vez que precisa deles, a Olaria baixa para `~/.local/share/olaria/tools`:

- o servidor oficial de C#, [Roslyn](https://github.com/dotnet/roslyn) (MIT), do NuGet
- o depurador [netcoredbg](https://github.com/Samsung/netcoredbg) (MIT), conferindo o SHA-256

## Como compilar

Além do que está acima, precisa do [Rust](https://rustup.rs) e, no Ubuntu:

```bash
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libfontconfig-dev
```

```bash
cargo run --release
```

A primeira compilação demora, porque inclui o framework de interface. O `rustup` baixa sozinho a
versão do Rust que o projeto usa. Para abrir algo direto: `cargo run --release -- caminho/Loja.slnx`.

## Desenvolvimento

| Pasta | Conteúdo |
|---|---|
| `crates/olaria-core` | Backend: projetos, soluções, documentos e preferências. Não conhece a interface |
| `crates/olaria/src/views` | Telas: mostram os dados que recebem e emitem eventos |
| `crates/olaria/src/workspace` | Conexão: leva os eventos das telas ao backend |
| `packaging` | Pacote `.deb` |

```bash
cargo test --workspace
```

Os testes de `crates/olaria/tests` abrem a janela inteira sem precisar de tela. Para salvar uma
imagem de cada passo:

```bash
OLARIA_SHOTS=/tmp/olaria cargo test -p olaria --test flow
```

Os testes que usam o .NET de verdade só rodam com `cargo test -- --include-ignored`.

## Branches

O projeto segue o gitflow:

- `main`: somente versões lançadas, marcadas com tag
- `develop`: integração, e base das novas funcionalidades
- `feature/<nome>`: sai de `develop` e volta para `develop`
- `release/<versão>`: sai de `develop` e vai para `main` e `develop`
- `hotfix/<versão>`: sai de `main` e vai para `main` e `develop`

## Lançamento

1. Em `release/<versão>`, atualizar `version` no `Cargo.toml` e o `CHANGELOG.md`
2. Integrar em `main` e marcar com a tag `v<versão>`
3. O GitHub Actions compila, testa a instalação e publica o `.deb` em Releases
4. Integrar de volta em `develop`

## Origem

A Olaria é uma implementação independente, baseada em documentação pública e no
comportamento observável. Não contém código nem recursos visuais do Visual Studio, e
não tem vínculo com a Microsoft ou a Anthropic. Visual Studio é marca da Microsoft.

A interface usa o [GPUI Kit](https://github.com/longbridge/gpui-kit) (Apache-2.0), os ícones
[Fluent](https://github.com/microsoft/fluentui-system-icons) (MIT) e as fontes Inter e Cascadia Code
(OFL). As licenças estão ao lado dos arquivos em `crates/olaria/assets`.

## Licença

A Olaria é licenciada sob a [MIT](LICENSE-MIT) ou a [Apache-2.0](LICENSE-APACHE), à sua escolha. Como contribuir e como avisar sobre falhas de segurança está em [CONTRIBUTING.md](CONTRIBUTING.md) e [SECURITY.md](SECURITY.md).
