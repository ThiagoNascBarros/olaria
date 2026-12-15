# Olaria

IDE para C# e .NET feita para Linux, inspirada na experiência do Visual Studio 2026.

> Olaria é a oficina onde se molda o barro, a cor de destaque da interface.

**Situação:** início do projeto. Ainda não há código executável.

## Etapas

| Etapa | Entrega |
|---|---|
| 0. Fundação | Janela, painéis encaixáveis, temas claro e escuro |
| 1. Editor e solução | Abrir `.sln`/`.slnx`, editar e salvar arquivos |
| 2. Inteligência C# | Completar, navegar, diagnosticar e refatorar |
| 3. Compilar e executar | Build, lista de erros, NuGet, perfis de execução |
| 4. Depuração | Breakpoints, passo a passo, variáveis, pilha |
| 5. Testes | Explorador de testes, cobertura |
| 6. Git | Alterações, histórico, branches, conflitos |
| 7. Web | Razor, arquivos `.http`, Hot Reload |
| 8. IA e extensões | Assistente, MCP, API de extensões |

As etapas 0 a 4 formam a primeira versão utilizável.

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
