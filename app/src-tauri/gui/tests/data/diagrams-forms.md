# Ways to write a diagram

The reader writes them like this, and a strict reader of Mermaid refuses many of them.

## forms 01

```mermaid
graph TD
    search --> Learn
    Learn --> teach
    teach --> search
```

## forms 02

```mermaid
graph LR
    App --> DB
    DB <--> MCP
```

## forms 03

```mermaid
graph TD; search((search)) --> teach((teach)); teach --> learn((learn)); learn --> search;
```

## forms 04

```mermaid
graph LR; App((App)) --> DB[(DB)]; DB --> MCP[MCP];
```

## forms 05

```mermaid
graph TD; A[Notedown<br/>CLI] --> B[(Server)];
```

## forms 06

```mermaid
graph LR
  A[md] --> B[mcp] --> C[claude ai agent]
```

## forms 07

```mermaid
graph LR
  A -- uses --> B
```

## forms 08

```mermaid
graph LR
  A -- e-mail --> B
```

## forms 09

```mermaid
graph LR
  A[Notedown] --> B[OCR model (qwen)]
```

## forms 10

```mermaid
graph TD; A --- B --> C
```

## forms 11

```mermaid
graph TD
  A --- B
  B <--> C
  C -.-> D
  D ==> E
  A[First]
  endpoint --> A
```

## forms 12

```mermaid
flowchart LR
  %% a comment
  style A fill:#fff
  subgraph S
  A -->|via| B
  end
```

## forms 13

```mermaid
flowchart TB
  A["Quoted [label]"] --> B{Decision}
  B -->|yes| C([Stadium])
  B -- no --> D[[Sub]]
  D --> E{{Hex}}
  E --> F>Flag]
  F --> G[/Para/]
```

## forms 14

```mermaid
flowchart BT
  A & B --> C
  C ---> D
  D ===> E
  E -. dotted .-> F
  F == thick ==> G
  G --x H
  H --o I
```

## forms 15

```mermaid
graph RL
  classDef big font-size:20px
  class A big
  linkStyle 0 stroke:#f00
  A:::big --> B
  click A callback
```

## forms 16

```mermaid
graph TD
  Notedown <--> SN[Super Note]
  Notedown --> OCR[OCR Model] --> MD[.md]
  MD -->|mcp| Claude[Claude AI Agent] <--> Crystalline
```

## forms 17

```mermaid
graph TD
  A["UI (macOS menu bar item)"] --> B[notedown CLI]
  B --> C[notedown server]
  C --> D[OCR]
  C --> E[Filesystem Files]
```

## forms 18

```mermaid
sequenceDiagram; participant U as User; U->>UI: click; UI-->>U: done
```

## forms 19

```mermaid
sequenceDiagram
  Web-Server->>DB: query
```

## forms 20

```mermaid
sequenceDiagram
    autonumber
    actor User
    participant UI
    participant S as Service
    User->>UI: click
    activate UI
    UI->>+S: call
    S-->>-UI: answer
    Note right of UI: wait
    loop every minute
      UI-)S: ping
    end
    alt ok
      UI->User: show
    else error
      UI--xUser: fail
    end
    deactivate UI
```

## strict 01-paren

```mermaid
graph TD
 A[call (Tom)] --> B[x]
```

## strict 02-dquote

```mermaid
graph TD
 A[5" pipe] --> B[x]
```

## strict 03-apos

```mermaid
graph TD
 A[Tom's list] --> B[x]
```

## strict 04-slash

```mermaid
graph TD
 A[a/b] --> B[1/2 cup]
```

## strict 05-slash-first

```mermaid
graph TD
 A[/home] --> B[x]
```

## strict 06-colon

```mermaid
graph TD
 A[Price: 5 EUR] --> B[10:30]
```

## strict 07-amp

```mermaid
graph TD
 A[Tom & Mia] --> B[x]
```

## strict 08-lt

```mermaid
graph TD
 A[5 < 7] --> B[a > b]
```

## strict 09-hash

```mermaid
graph TD
 A[#1 plan] --> B[x]
```

## strict 10-arrow-paren

```mermaid
graph TD
 A[a] -->|yes (ok)| B[x]
```

## strict 11-curly

```mermaid
graph TD
 A[a {b}] --> B[x]
```

## strict 12-inner-bracket

```mermaid
graph TD
 A[list [1]] --> B[x]
```

## strict 13-pipe

```mermaid
graph TD
 A[a|b] --> B[x]
```

## strict 14-end-id

```mermaid
graph TD
 A[a] --> end[x]
```

## strict 15-umlaut-id

```mermaid
graph TD
 Größe[a] --> Übung[x]
```

## strict 16-percent

```mermaid
graph TD
 A[100%] --> B[50 % done]
```

## strict 17-question

```mermaid
graph TD
 A[Why?] --> B[!!!]
```

## strict 18-dashes

```mermaid
graph TD
 A[a - b] --> B[a -- b]
```

## strict 19-arrow-in

```mermaid
graph TD
 A[a -> b] --> B[x]
```

## strict 20-list

```mermaid
graph TD
 A[1. first] --> B[- second]
```

## strict 21-at

```mermaid
graph TD
 A[me@home] --> B[x]
```

## strict 22-br

```mermaid
graph TD
 A[one<br>two] --> B[x<br/>y]
```

## strict 23-diamond-paren

```mermaid
graph TD
 A{ok (really)?} --> B[x]
```

## strict 24-num-id

```mermaid
graph TD
 1[a] --> 2[b]
```

## strict 25-space-id

```mermaid
graph TD
 my box[a] --> B[b]
```

## strict 26-symbols

```mermaid
graph TD
 A[🌱] --> B[→ next]
```

## strict 27-star

```mermaid
graph TD
 A[* star *] --> B[_x_]
```

## strict 28-backtick

```mermaid
graph TD
 A[`code`] --> B[x]
```

## strict 29-empty

```mermaid
graph TD
 A[] --> B[x]
```

## strict 30-edge-quote

```mermaid
graph TD
 A -->|"yes"| B
```

## strict 31-round-paren

```mermaid
graph TD
 A(call (Tom)) --> B[x]
```

## strict 32-quoted-paren

```mermaid
graph TD
 A["call (Tom)"] --> B["list [1]"]
```

## strict 33-subgraph-title

```mermaid
graph TD
 subgraph My home (old)
 A[a] --> B[b]
 end
```
