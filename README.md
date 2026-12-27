# Hub de Recomps

Uma roda de seleção para abrir os seus recomps no PC e levar o save de um para o outro.

> **🤖 Este projeto é 100% vibe codado.** Todo o código foi escrito por IA (Claude), a partir de ideias e pedidos em conversa. Nenhuma pessoa revisou o código linha por linha. Use por sua conta e guarde uma cópia dos seus saves.

![A roda com cinco projetos](docs/roda.png)

## O que faz

- **Abre o launcher** do projeto em que você clicar e se fecha.
- **Mostra quem tem o save mais recente**, pela data do arquivo.
- **Copia o save** de um projeto para outro. Antes, guarda o save do destino em `backups` e confere todos os arquivos. Se um dos dois jogos estiver aberto, não copia.
- **Copia o save mais recente para todos** de uma vez: em "Copiar save", clique em "Mais recente para todos". Ele mostra de onde sai e para onde vai antes de copiar, faz o backup de cada um e pula quem já tem o mesmo save, quem está aberto e quem não tem pasta de saves. "Mais recente" é pela data, não pelo progresso no jogo.
- **Tem sons** ao abrir, fechar, passar o mouse, abrir um projeto e copiar saves. São feitos pelo próprio programa. Para desligar: "Editar lista" e depois "Som: ligado".
- **Adiciona projetos** pelo próprio app: escolha o `.exe` e ele procura a pasta de saves. Cabem até 8.

## Como usar

1. Baixe o `Hub-de-Recomps.zip` em **Releases** e extraia numa pasta sua, como Documentos.
2. Abra o `Hub de Recomps.exe`. Na primeira vez, um tutorial curto mostra como adicionar o primeiro projeto.
3. Se o projeto for novo, abra o jogo por ele uma vez antes, para a pasta de saves existir.

O programa não é assinado, então o Windows pode mostrar um aviso na primeira abertura. Se preferir, compile você mesmo.

Teclado: setas escolhem, Enter confirma, Esc volta e C começa uma cópia.

A lista fica no `hub.ini` e os backups na pasta `backups`, os dois ao lado do programa. O hub não usa a internet.

## Requisitos

Windows 10 ou 11, de 64 bits. Os projetos e o jogo não vêm junto.

## Compilar

Precisa do [Rust](https://rustup.rs) e do PowerShell 7:

```powershell
pwsh montar.ps1
```

O programa sai em `target\release\hub-recomps.exe`. Para os testes, `cargo test`.

## English

A radial launcher for recomp projects on Windows. It opens each project's launcher, shows which one has the newest save, and copies saves between them, one at a time or the newest one to all of them, always backing up the destination first. The interface is in Portuguese.

**This project is 100% vibe coded:** all of the code was written by AI (Claude) from ideas and requests in conversation, with no line-by-line human review. Use it at your own risk and keep a copy of your saves.

## Aviso

Projeto de fã, sem ligação com os donos dos jogos ou com os projetos que ele abre. Os nomes e ícones são dos seus donos. Não inclui nenhum arquivo do jogo.

## Licença

[MIT](LICENSE)
