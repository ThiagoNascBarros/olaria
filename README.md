# Olaria

IDE para C# e .NET feita para Linux, inspirada na experiência do Visual Studio 2026.

> Olaria é a oficina onde se molda o barro, a cor de destaque da interface.

## Progresso

<!-- Ao concluir uma etapa: troque o bloco dela para 🟩, o da próxima para 🟧 e ajuste a contagem, a etapa atual e a tabela. -->

### 🟧⬜⬜⬜⬜ ┃ ⬜⬜⬜⬜

**0 de 9 etapas concluídas** · 🟩 concluída · 🟧 em andamento · ⬜ pendente

**Etapa atual: 0. Fundação.** O design da interface está pronto; o código ainda não começou.

| Etapa | Entrega | Situação |
|---|---|---|
| **0. Fundação** | Janela, painéis encaixáveis, temas claro e escuro | 🟧 Em andamento |
| 1. Editor e solução | Criar projeto de console, abrir `.sln`/`.slnx`, editar e salvar arquivos | ⬜ Pendente |
| 2. Inteligência C# | Completar, navegar, diagnosticar e refatorar | ⬜ Pendente |
| 3. Compilar e executar | Build, lista de erros, NuGet, perfis de execução | ⬜ Pendente |
| 4. Depuração | Breakpoints, passo a passo, variáveis, pilha | ⬜ Pendente |
| 5. Testes | Explorador de testes, cobertura | ⬜ Pendente |
| 6. Git | Alterações, histórico, branches, conflitos | ⬜ Pendente |
| 7. Web | Razor, arquivos `.http`, Hot Reload | ⬜ Pendente |
| 8. IA e extensões | Assistente, MCP, API de extensões | ⬜ Pendente |

As etapas 0 a 4, antes da divisória, formam a primeira versão utilizável.

## Branches

O projeto segue o gitflow:

- `main`: somente versões lançadas, marcadas com tag
- `develop`: integração, e base das novas funcionalidades
- `feature/<nome>`: sai de `develop` e volta para `develop`
- `release/<versão>`: sai de `develop` e vai para `main` e `develop`
- `hotfix/<versão>`: sai de `main` e vai para `main` e `develop`

## Origem

A Olaria é uma implementação independente, baseada em documentação pública e no
comportamento observável. Não contém código nem recursos visuais da Microsoft, e
não tem vínculo com a Microsoft ou a Anthropic. Visual Studio é marca da Microsoft.
