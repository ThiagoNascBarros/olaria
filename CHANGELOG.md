# Changelog

## 0.9.0

### Build

- **Build output like Visual Studio:** choose the verbosity (quiet to diagnostic), save a binary log, and read a "succeeded/failed" summary at the end. Cancel a build with `Ctrl+Break`
- **Output per source:** pick Build, Tests, Debug, Git, Packages, Container Tools and more in "Show output from", each with its own lines
- **Publish** a project to a folder with `.pubxml` profiles: configuration, target runtime, self-contained, single file, trimming and ReadyToRun

### Running

- **Launch profiles** screen for `launchSettings.json`: command line arguments, working directory, environment variables, URLs and launch browser, with the JSON kept in step
- **Manage User Secrets** opens the project's `secrets.json`, creating the `UserSecretsId` the first time

### Testing

- **Test Explorer** with traits (`[Trait]`, `[Category]`, `[TestCategory]`), grouping by hierarchy, outcome or trait, state filters, search, and the result with stack trace links and standard output
- Shortcuts: `Ctrl+R, A` runs all, `Ctrl+R, F` the failed ones, `Ctrl+R, L` repeats the last run, `Ctrl+E, T` opens the explorer
- **Code coverage** for all tests: results by assembly, class and method, and the covered, partly covered and uncovered lines colored in the editor
- **Playlists** (`.playlist`), **run settings** (`.runsettings`) and **run tests after build**

### Web

- **CSS, HTML, JavaScript and TypeScript** with errors, completion, hover and Format Document, using the VS Code language servers (installed with `npm` the first time; needs Node.js)
- **Endpoints Explorer:** the endpoints of minimal APIs and controllers. Double click opens the code, and "Generate request" writes it to the project's `.http` file

### Containers

- **Add › Docker Support** writes the same `Dockerfile` Visual Studio does, the `.dockerignore` and the "Container (Dockerfile)" profile. **Container Orchestrator Support** writes `docker-compose.yml`
- **Run and debug in a container:** with that profile, `Ctrl+F5` and `F5` run the build output on the image's `base` stage, with breakpoints, variables and stepping inside the container
- **Containers window:** start, stop, restart and remove, with the environment, labels, ports, volumes, logs and files of each container

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.9.0_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. Docker features need Docker Engine; web languages need Node.js. Everything else Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.8.0

### Git repository

- **Git Repository window** (`Ctrl+0, Ctrl+R`): local and remote branches and tags on the left, the history with a colored graph in the middle, and the details of a commit with its files. Search by message, author or hash
- **Branches without dialogs:** create, rename (`F2`), switch, merge, rebase, track and delete, from the window, the Git panel or the status bar. When your changes are in the way, stash them and switch, or discard them
- **Merges and rebases that stop halfway** show in the Git panel, to continue, skip a commit or abort
- **Commit actions:** cherry-pick one or several commits, revert, and reset with an undo for 30 seconds. Create tags and push them
- **Compare** two commits, two branches, or a commit with your files

### Changes and commits

- **Marks in the margin** for added, changed and deleted lines as you type. Click one to see the change, stage it or undo it, and move between them with `Alt+F5` and `Shift+Alt+F5`
- **Stage part of a file:** a block or only the selected lines
- **Amend** the last commit, **stash** with a message, and commit and push or sync in one step
- **Merge editor:** incoming and current on top, the result below. Tick one side or both, or type the result. You can stop halfway and come back to it

### File history

- **Blame** (`Ctrl+0, Ctrl+A`): commit, author and date next to the code, and optionally on the current line. Annotate the previous revision to go further back
- **History** of a file, a folder or the selected lines, following files that were renamed
- Compare a file with its previous or unmodified version, including changes you have not saved

### Working with servers

- **Clone a repository** from the start screen, with progress, and open its solution
- **Passwords, SSH passphrases and new servers** are asked in the panel, and kept by Git's credential helper only if you want
- **Sync**, cancel any operation, and edit the remotes in the Git settings tab. When a push is refused, pull and push again in one click
- **GitHub pull requests:** sign in with a personal access token, kept in the system keyring. List the open ones, read and answer comments on the lines, comment on any line, check out the branch, and create one from the branch you just pushed

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.8.0_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. Everything else Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.7.0

### Inspecting values

- **DataTips:** hover an expression while stopped to see its value, open its members and change it. Pin it to the code with a comment, and it stays with the session
- **Immediate window** (`Ctrl+Alt+I`): evaluate expressions and assign values in the current frame, with history
- **Autos** (`Ctrl+Alt+V, A`), **QuickWatch** (`Shift+F9`), and Locals and Watch with values edited in place and highlighted when they change
- **Visualizers:** open a text as text, JSON, XML or HTML, and a collection as a table with a filter and CSV export

### Breakpoints

- **Settings next to the code** (`Alt+F9, C`): condition, hit count, thread or process filter, remove once hit, and enable only after another breakpoint
- **Tracepoints:** write a message to the Output without stopping, with values and `$FUNCTION`, `$CALLER`, `$TID` and others
- **Function breakpoints** (`Ctrl+K, B`)
- **Breakpoints window:** labels, search, enable, export and import. Each kind has its own icon in the margin

### Running the program

- **Run to Cursor** (`Ctrl+F10`), Force Run to Cursor, and **Run to Click** with the green arrow under the mouse
- **Step Into Specific:** pick which call of the line to enter
- **Just My Code**, step over properties, and external code collapsed in the call stack
- **Hot Reload with the debugger** (`Alt+F10`): saving a file changes the running program, and breakpoints follow the new code. A change that .NET cannot apply shows up in the Error List, with a button to restart. Works with the .NET SDK 10 and 11. While stopped, the current method finishes with the old code and the next call uses the new one

### Processes and threads

- **Attach to Process** (`Ctrl+Alt+P`), Reattach (`Shift+Alt+P`) and Detach All
- **Multiple startup projects:** `F5` starts all of them, and each program has its own debugging session
- **Threads** (`Ctrl+Alt+H`), **Parallel Stacks** (`Ctrl+Shift+D, S`) and **Modules** (`Ctrl+Alt+U`)

### Diagnostics

- **Diagnostic Tools** (`Ctrl+Alt+F2`): memory and CPU charts while you debug, live .NET counters, and memory snapshots compared by type
- **Performance Profiler** (`Alt+F2`): the functions that use the most CPU and the call tree with its hot path. Double-click a function to open its code
- Snapshots, counters and the CPU profile use Microsoft's `dotnet-gcdump`, `dotnet-counters` and `dotnet-trace` (about 120 MB), downloaded only when you ask

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.7.0_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. Everything else Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.6.0

### C# editing

- **Quick Info** (mouse over a symbol or `Ctrl+K, Ctrl+I`) with colored signatures and documentation, and **Parameter Info** (`Ctrl+Shift+Space`) with the current parameter in bold and the overloads on `↑`/`↓`
- **Inlay hints** for parameter names and, optionally, for the types of `var`, lambdas, `new()` and collections: always on, only while `Alt+F1` is held, or off
- **Semantic colors:** classes, structs, interfaces, methods, parameters, locals and fields have their own colors in both themes, and obsolete symbols are struck through
- **Refactor** menu: Extract Method (`Ctrl+R, Ctrl+M`), Extract Interface (`Ctrl+R, Ctrl+I`), Encapsulate Field (`Ctrl+R, Ctrl+E`), Introduce Variable or Constant, Move Type to its own file and Sync Namespace. Changes to several files are previewed first, and you choose which ones go in
- **Rename in place** (`F2`), with `Shift+Enter` to preview
- **Code Cleanup** (`Ctrl+K, Ctrl+E`): two profiles made of 29 fixers, run on the document, on save, or on a whole project or solution
- **CodeLens:** references (`Alt+2`), test status, last author and changes above types and members. Each indicator can be turned off

### Navigation

- **Peek Definition** (`Alt+F12`): read and edit the definition without leaving the file
- **Go to Implementation** (`Ctrl+F12`), **Go to Base** (`Alt+Home`) and Go to Type Definition
- **Call Hierarchy** (`Ctrl+K, Ctrl+T`) and type hierarchy, in the Hierarchy window
- **Library code:** `F12` on a type of a package or of .NET opens its original source through Source Link, or the decompiled code
- **Class View** (`Ctrl+Shift+C`) and **Object Browser** (`Ctrl+Alt+J`), with the types of your projects, of packages and of .NET

### Razor and Blazor

- **Full C# in `.razor` and `.cshtml`:** colors, completions, Quick Info, `F12`, references, quick actions and live errors
- Completions for components and their parameters, tag helpers, HTML tags and attributes, and document formatting that arranges HTML and C# together
- Renaming a component also renames its `.razor.cs` and `.razor.css` and updates every use

### Errors and code style

- **Error List** (`Ctrl+\, E`): filter by scope, by source (build, IntelliSense or both) and by text, sort by any column, and open the documentation from the error code. An error found by both the build and the C# server shows once
- **Entire solution analysis:** optionally lists the errors of files you never opened, under `Ferramentas > Opções do editor` (Tools > Editor options)
- **Suppress**, **Set severity** and **Fix all** (document, project or solution) in the context menu of an error
- **`.editorconfig` designer:** set C# style preferences and analyzer severities on a screen, with examples. Comments and order in the file are kept

### Fixed

- The NuGet, project properties and Git difference tabs have their close button back
- Sticky scroll showed the wrong member when there was space between lines, as below a peeked definition

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.6.0_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. Everything else Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.5.0

### Editor

- **Bookmarks** (`Ctrl+K, Ctrl+K`): mark lines, with the icon in the margin and a mark on the scrollbar. `Ctrl+K, Ctrl+N` and `Ctrl+K, Ctrl+P` go through them across files, `Ctrl+K, Ctrl+L` clears them. They follow your edits, are saved with the session and survive renames
- **Bookmarks window** (`Ctrl+K, Ctrl+W`): enable or disable each bookmark, rename it in place, group bookmarks in folders and move through a folder with `Ctrl+Shift+K, Ctrl+Shift+N/P`
- **Task List** (`Ctrl+\, Ctrl+T`): `TODO`, `HACK`, `UNDONE` comments and merge conflicts in the current document, open documents, current project or whole solution, with sorting, search and your own tokens and priorities
- **JSON with schemas:** `appsettings.json`, `launchSettings.json`, `global.json`, `package.json`, `tsconfig.json`, `dotnet-tools.json` and `libman.json` get completions, descriptions on hover and schema warnings. A `Schema:` bar on top shows the schema in use and lets you pick another one or none. `"$schema"` in the file is honored
- **YAML:** GitHub Actions workflows, Dependabot, Docker Compose and GitLab CI files are checked against their schema
- **XML and project files:** malformed XML is underlined, `>` closes the tag, and `.csproj`, `.props` and `.targets` complete MSBuild elements, properties and values. `Shift+Alt+F` formats JSON and XML
- **Markdown:** a bar with bold (`Ctrl+B`), italic (`Ctrl+I`), link, code and lists, and a side-by-side preview (`Ctrl+K, V`) that follows the text

### Compare

- **Compare with...** in the file menu of the Solutions tree: pick a second file (or browse for one outside the solution) and see both side by side or inline, with "ignore whitespace" and `F8`/`Shift+F8` between differences. Unsaved text is compared as it is, and saving refreshes the comparison
- **Compare with saved version** in the tab and editor menus

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.5.0_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. Everything else Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.4.0

### Navigation

- **Go to All** (`Ctrl+T`): one box finds files, types, members and C# symbols, with filter buttons and Visual Studio's prefixes (`f:`, `r:`, `t:`, `m:`, `#`, `:`). `Ctrl+P` opens it on files, and `Ctrl+1, F/R/T/M/S` opens it already filtered. Matches by initials (`PS` finds `PedidoServico`), previews the file with the arrows and can search only the current document
- **Go to Line** (`Ctrl+G`), with a warning when the number is out of range
- **Navigate Backward and Forward** (`Alt+←`, `Alt+→`, the mouse's side buttons and the buttons in the editor bar, each with a list of recent places)

### Editor

- **Outlining:** fold classes, methods, blocks, `#region`, comments and `using` lines from the gutter, with the `Ctrl+M` chords of Visual Studio (`Ctrl+M, Ctrl+M`, `Ctrl+M, Ctrl+L`, `Ctrl+M, Ctrl+O` and others) under `Editar > Estrutura de Tópicos` (Edit > Outlining). Folds come back when you reopen the solution
- **Sticky scroll:** the headers of the class and method you are in stay at the top while scrolling
- **Scrollbar marks:** unsaved lines, Git changes, errors and warnings, breakpoints and the cursor line show on the scrollbar
- **Map mode:** the scrollbar can show a miniature of the code, with a preview when the mouse is over it. Both modes are under `Ferramentas > Opções do editor > Barra de rolagem` (Tools > Editor options > Scrollbar)
- **Code snippets:** 40 C# snippets (`prop`, `ctor`, `for`, `foreach`, `if`, `try`, `switch`, `testc`, `testm` and more). Type the shortcut and press `Tab`, then `Tab` and `Shift+Tab` go through the fields and `Enter` finishes. `Ctrl+K, Ctrl+X` inserts a snippet and `Ctrl+K, Ctrl+S` surrounds the selection with one. Snippets that need a `using` add it
- **Code Snippets Manager** (`Ctrl+K, Ctrl+B`): browse the snippets and import your own `.snippet` files, in Visual Studio's format
- **Clipboard history** (`Ctrl+Shift+V`): paste any of the last 20 things you copied or cut

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.4.0_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. Everything else Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.3.0

### Solutions tree

Right-clicking a node in the `Soluções` (Solutions) tree opens a context menu, like Visual Studio's:

- **New item** (`Ctrl+Shift+A`): a dialog with 28 templates, a preview and a suggested name, that follows the project's `.editorconfig`
- **New folder** and **New solution folder**, named right in the tree
- **Rename** (`F2`) files and folders; renaming a `.cs` offers to rename its type and references too
- **Delete** (`Delete`) sends files and folders to the Linux trash, after asking
- **Copy**, **Cut** and **Paste** (`Ctrl+C`, `Ctrl+X`, `Ctrl+V`) files and folders, asking what to do when the name already exists. Open tabs and breakpoints follow a moved file
- **Solution and project actions:** build, rebuild, clean, restore and manage NuGet packages, edit the project file, copy the full path, open the folder in the file manager or in a terminal, rename the solution
- **Add a new or existing project** to the solution, and **remove** one from it
- **Startup project:** choose which project `Iniciar` (Start) runs, or let it follow the open file. The choice is saved with the solution
- **Search and filters:** find files by name or content (`Ctrl+;`), show only pending changes or open files, show all files, sync with the active document and scope the tree to a folder

### Projects

- **New project from any .NET template:** class library, Web API, MVC, Blazor, Worker, tests and any other project template installed in the SDK, in three steps
- **Project properties** (`Alt+Enter`): edit the `.csproj` on a screen, with search and a value per configuration, keeping the file's formatting
- **Dependencies:** each project lists its packages, projects, frameworks and analyzers, with warnings for vulnerable and deprecated packages, and a reference manager
- **Configuration, platform and SDK:** choose them in the toolbar and the status bar, edit them in the configuration manager, and open `.slnf` solution filters
- **NuGet for the whole solution:** update, consolidate and uninstall in bulk with a preview, central package management, package sources and sign-in to private sources. Saving a private source's password needs the `libsecret-tools` package

### Editor

- **Multiple cursors and block selection**, plus commands to duplicate, move, delete, join and comment lines
- **Quick find and replace** (`Ctrl+F`, `Ctrl+H`) with regex, and **replace in files** (`Ctrl+Shift+H`) with a preview and undo
- **Tabs and groups:** pinned tabs, preview tab, side-by-side groups, split editor and vertical tabs. The layout comes back when you reopen the solution
- **Easier reading:** colored bracket pairs, highlighted references, word wrap, visible whitespace and column guides
- `Ctrl+]` now goes to the matching bracket; indent and unindent with `Tab` and `Shift+Tab`

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.3.0_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. Everything else Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.2.0

### What's new

- **Autosave**, on by default: saves one second after you stop typing. Under `Arquivo > Salvar automaticamente` (File > Autosave) you can save only when you switch tabs or windows, or turn it off. If another program changes the file, Olaria stops and asks which version to keep
- **Linux terminal:** the arrow next to `Iniciar` (Start) chooses whether the program runs in an Olaria tab or in a system terminal window, also when debugging and with Hot Reload
- **Scale and zoom:** `Ctrl` `+`, `Ctrl` `-` and `Ctrl` `0` change the size of the whole app, and `Ctrl` with the mouse wheel changes only the code size. Both are in the `Exibir` (View) menu
- **Menus with icons**, and a toolbar without `Novo projeto` (New project) and `Abrir` (Open), which stay in the `Arquivo` (File) menu and on the start screen

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.2.0_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. Everything else Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.1.2

### Fixes

- Choosing a quick action closed the app
- The "Corrigir Tudo" (Fix All) and "Mover tipo para outro arquivo" (Move type to another file) actions did nothing
- An action that can't be applied right now explains why

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.1.2_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. What Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.1.1

### Fix

- With the terminal in use, switching tabs in the bottom panel made the shortcuts and the toolbar buttons, `Parar` (Stop) included, stop responding until you clicked somewhere else

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.1.1_amd64.deb`. Requires Wayland with Vulkan, on Ubuntu 24.04, Debian 13 or newer, and the .NET SDK 10. What Olaria does is in the [0.1.0](https://github.com/ThiagoNascBarros/olaria/releases/tag/v0.1.0) notes.

## 0.1.0

First release of Olaria, an IDE for C# and .NET on Linux.

### What it does

- **Projects:** creates console projects and opens `.sln`, `.slnx`, `.csproj` or a folder
- **Editor:** tabs, dockable panels, light and dark themes, `.editorconfig`, find in files and recovery of unsaved changes
- **C#:** completions, live errors, go to definition, find references, rename, quick actions and formatting, powered by the official Roslyn server
- **Build and run:** error list, run profiles, integrated terminal and NuGet packages
- **Debugging:** conditional breakpoints, stepping, variables, watch, call stack and exceptions, powered by netcoredbg
- **Tests:** discovers, runs and debugs xUnit, NUnit and MSTest tests
- **Git:** changes, diffs, commits, branches, history, conflicts and push
- **Web:** `.http` files, Hot Reload and syntax highlighting for HTML, Razor, CSS and JavaScript

### Install

Download the `.deb` below and install it with `sudo apt install ./olaria_0.1.0_amd64.deb`.

Requires a **Wayland** session with a **Vulkan** driver, on Ubuntu 24.04, Debian 13 or newer, and the **.NET SDK 10**. When you open your first solution, Olaria downloads the C# server (about 280 MB); on your first debug session, the debugger (3.5 MB).

### Known limitations

- Packages are only available for x86-64 processors
- The new project screen only creates console projects; other project types open normally
- C# inside Razor pages has no syntax highlighting or completions
- There is no AI assistant and no extensions
