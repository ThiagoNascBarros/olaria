# Security policy

## Supported versions

Only the latest release on the [Releases](https://github.com/ThiagoNascBarros/olaria/releases)
page gets security fixes.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private report instead: on the repository's
**Security** tab, choose **Report a vulnerability**. Include what you found, how to reproduce it
and which version you used.

Once a fix is released, the report can be made public, with credit to you if you want it.

## Scope

Olaria runs the .NET SDK, the Roslyn language server, netcoredbg, `git` and `curl` on your
machine, and downloads Roslyn and netcoredbg on first use. Problems in how Olaria downloads,
checks or runs these tools are in scope. Bugs inside the tools themselves should go to their own
projects.
