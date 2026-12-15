# Novidades

## 0.2.0

### O que muda

- **Salvamento automático**, já ligado: grava um segundo depois de você parar de digitar. Em Arquivo > Salvar automaticamente dá para gravar só ao trocar de aba ou de janela, ou desligar. Se outro programa mudar o arquivo, a Olaria para e pergunta qual versão fica
- **Terminal do Linux:** a seta ao lado de Iniciar escolhe se o programa roda em uma aba da Olaria ou em uma janela do terminal do sistema, também ao depurar e com Hot Reload
- **Escala e zoom:** `Ctrl` `+`, `Ctrl` `-` e `Ctrl` `0` mudam o tamanho do aplicativo inteiro, e `Ctrl` com a roda do mouse muda só o do código. Os dois estão no menu Exibir
- **Menus com ícones**, e a barra de ferramentas sem Novo projeto e Abrir, que ficam no menu Arquivo e na tela inicial

### Para instalar

Baixe o `.deb` abaixo e instale com `sudo apt install ./olaria_0.2.0_amd64.deb`. Precisa de Wayland com Vulkan, em Ubuntu 24.04, Debian 13 ou mais novos, e do .NET SDK 10. O que mais a Olaria faz está nas notas da [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0).

## 0.1.2

### Correções

- Escolher uma ação rápida fechava o aplicativo
- As ações "Corrigir Tudo" e "Mover tipo para outro arquivo" não faziam nada
- Uma ação que não pode ser aplicada agora explica o motivo

### Para instalar

Baixe o `.deb` abaixo e instale com `sudo apt install ./olaria_0.1.2_amd64.deb`. Precisa de Wayland com Vulkan, em Ubuntu 24.04, Debian 13 ou mais novos, e do .NET SDK 10. O que a Olaria faz está nas notas da [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0).

## 0.1.1

### Correção

- Com o terminal em uso, trocar de aba no painel de baixo fazia os atalhos e os botões da barra, inclusive o Parar, deixarem de responder até um clique em outro lugar

### Para instalar

Baixe o `.deb` abaixo e instale com `sudo apt install ./olaria_0.1.1_amd64.deb`. Precisa de Wayland com Vulkan, em Ubuntu 24.04, Debian 13 ou mais novos, e do .NET SDK 10. O que a Olaria faz está nas notas da [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0).

## 0.1.0

Primeira versão da Olaria, uma IDE para C# e .NET no Linux.

### O que ela faz

- **Projetos:** cria projetos de console e abre `.sln`, `.slnx`, `.csproj` ou uma pasta
- **Editor:** abas, painéis encaixáveis, temas claro e escuro, `.editorconfig`, busca em arquivos e recuperação do que não foi salvo
- **C#:** sugestões, erros ao vivo, definição, referências, renomear, ações rápidas e formatação, com o servidor oficial Roslyn
- **Compilar e executar:** lista de erros, perfis de execução, terminal integrado e pacotes NuGet
- **Depuração:** pontos de interrupção com condição, passo a passo, variáveis, inspeção, pilha e exceções, com o netcoredbg
- **Testes:** encontra, executa e depura testes do xUnit, NUnit e MSTest
- **Git:** alterações, diferenças, commits, branches, histórico, conflitos e envio ao servidor
- **Web:** arquivos `.http`, Hot Reload e cores para HTML, Razor, CSS e JavaScript

### Para instalar

Baixe o `.deb` abaixo e instale com `sudo apt install ./olaria_0.1.0_amd64.deb`.

Precisa de uma sessão **Wayland** com driver **Vulkan**, em Ubuntu 24.04, Debian 13 ou mais novos, e do **.NET SDK 10**. Na primeira solução aberta, a Olaria baixa o servidor de C# (cerca de 280 MB); na primeira depuração, o depurador (3,5 MB).

### O que ainda falta

- Só há pacote para processadores x86-64
- A tela de novo projeto cria apenas projetos de console; outros tipos são abertos normalmente
- O C# dentro de páginas Razor não tem cores nem sugestões
- Não há assistente de IA nem extensões
