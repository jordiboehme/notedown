# Diagrams as people draw them

## usual 01-td3

```mermaid
graph TD
    A[Idea] --> B[Sketch]
    B --> C[Prototype]
```

## usual 02-cycle

```mermaid
graph TD
    plan((plan)) --> build((build))
    build --> learn((learn))
    learn --> plan
```

## usual 03-lr-both

```mermaid
graph LR
    App((App)) --> DB[(DB)]
    DB <--> Cache[Cache]
```

## usual 04-lr5-label

```mermaid
graph LR
    A[Garden shop] <--> B[Order list]
    A --> C[Stock check]
    C --> D[Invoice]
    D -->|mail| E[Customer]
    E <--> F[Support desk]
```

## usual 05-tb-decision

```mermaid
flowchart TB
    S([Start]) --> Q{Rain today?}
    Q -->|yes| U[Take umbrella]
    Q -->|no| B[Take bike]
    U --> W[Walk to work]
    B --> W
    W --> E([End])
```

## usual 06-bt

```mermaid
graph BT
    R[Roots] --> T[Trunk]
    T --> L[Left branch]
    T --> M[Middle branch]
    T --> N[Right branch]
    M --> F[Fruit]
```

## usual 07-rl

```mermaid
graph RL
    A[Paper] --> B[Scanner]
    B --> C[Archive]
    C -->|copy| D[Backup]
```

## usual 08-arrows

```mermaid
flowchart LR
    A[Phone] -.-> B[Router]
    B ==> C[Server]
    C --- D[Disk]
    A -. sync .-> C
    B == fast ==> E[Tablet]
    D <--> E
```

## usual 09-two-way-pair

```mermaid
graph TD
    user[User] --> ui[UI]
    ui --> service[Service]
    service --> ui
    ui --> user
```

## usual 10-self-loop

```mermaid
graph TD
    A[Read mail] --> B{Important?}
    B -->|yes| C[Answer]
    B -->|later| B
    C --> A
```

## usual 11-subgraphs

```mermaid
flowchart LR
    subgraph home[At home]
        N[Notebook] --> S[Small server]
    end
    subgraph work[At work]
        P[Printer] --> Q[Shared drive]
    end
    S -->|every night| Q
    Q --> R[Report]
```

## usual 12-nested-subgraphs

```mermaid
flowchart TD
    subgraph house[House]
        subgraph ground[Ground floor]
            K[Kitchen] --> L[Living room]
        end
        subgraph upper[Upper floor]
            B[Bedroom] --> T[Bathroom]
        end
        L -->|stairs| B
    end
    G[Garden] --> K
```

## usual 13-long-br

```mermaid
flowchart TD
    A["Collect all receipts<br/>from the last three months<br/>and sort them by date"] --> B["Type the sums into<br/>the big spreadsheet"]
    B --> C{"Does the total match<br/>the bank statement?"}
    C -->|"no, search<br/>the difference"| A
    C -->|yes| D["Send everything to the tax office before the end of May"]
```

## usual 14-umlauts

```mermaid
graph LR
    A[Frühstück] --> B[Brötchen holen]
    B --> C[Käse und Äpfel]
    C -->|später| D[Größe prüfen]
    D --> E[Straße überqueren]
```

## usual 15-japanese

```mermaid
graph TD
    A[朝ごはん] --> B[電車に乗る]
    B --> C{雨ですか}
    C -->|はい| D[傘を買う]
    C -->|いいえ| E[公園を散歩する]
    D --> F[会社]
    E --> F
```

## usual 16-emoji

```mermaid
graph LR
    A[🌱 Seed] --> B[🌿 Plant]
    B --> C[🍅 Tomato]
    C -->|☀️ sun| D[🥗 Salad]
```

## usual 17-quotes

```mermaid
flowchart TD
    A["Say #quot;hello#quot; (loud)"] --> B["Tom & Anna's list: [milk, eggs]"]
    B --> C["5 < 7 and 9 > 3"]
    C --> D["Price: 100% / 12 = ?"]
```

## usual 18-tree12

```mermaid
graph TD
    A[Trip] --> B[Before]
    A --> C[There]
    A --> D[After]
    B --> E[Tickets]
    B --> F[Hotel]
    B --> G[Packing]
    C --> H[Museum]
    C --> I[Beach]
    C --> J[Food]
    D --> K[Photos]
    D --> L[Laundry]
```

## usual 19-process25

```mermaid
flowchart TD
    A([Order arrives]) --> B[Check address]
    B --> C{Address ok?}
    C -->|no| D[Call customer]
    D --> B
    C -->|yes| E[Check stock]
    E --> F{In stock?}
    F -->|no| G[Order from supplier]
    G --> H[Wait for delivery]
    H --> E
    F -->|yes| I[Reserve items]
    I --> J[Print label]
    I --> K[Print invoice]
    J --> L[Pack box]
    K --> L
    L --> M{Heavy?}
    M -->|yes| N[Freight company]
    M -->|no| O[Normal post]
    N --> P[Hand over]
    O --> P
    P --> Q[Send tracking mail]
    Q --> R{Delivered?}
    R -->|no| S[Ask carrier]
    S --> T[Refund or resend]
    T --> U[Write to customer]
    U --> V[Close case]
    R -->|yes| W[Ask for rating]
    W --> X[Archive]
    V --> X
    X --> Y([Done])
```

## usual 20-lr12

```mermaid
graph LR
    A[Camera] --> B[Import]
    B --> C[Sort]
    C --> D[Edit]
    D --> E[Export]
    E --> F[Web page]
    E --> G[Photo book]
    E --> H[Frame]
    C --> I[Trash]
    D --> J[Draft folder]
    J --> D
    G --> K[Print shop]
    K --> L[Family]
```

## usual 21-star

```mermaid
graph TD
    M[Team] --- A[Design]
    M --- B[Code]
    M --- C[Tests]
    M --- D[Docs]
    M --- E[Support]
    M --- F[Sales]
    M --- G[Music]
```

## usual 22-two-parts

```mermaid
graph TD
    A[search] --> B[learn]
    B --> C[teach]
    C --> A
    X[Phone] --> Y[(Store)]
    Z[Laptop] <--> Y
```

## usual 23-ampersand

```mermaid
graph TD
    A[Flour] & B[Eggs] & C[Milk] --> D[Dough]
    D --> E[Pan] & F[Oven]
    E --> G[Pancake]
    F --> H[Cake]
```

## usual 24-text-arrow

```mermaid
graph LR
    A[Writer] -- sends draft --> B[Editor]
    B -- asks questions --> A
    B -- approves --> C[Printer]
    C -- proof copy --> A
```

## usual 25-shapes-semicolons

```mermaid
graph TD; A[Box] --> B(Round); B --> C([Pill]); C --> D[[Sub]]; D --> E[(Data)]; E --> F((Circle)); F --> G{Choice}; G --> H{{Hexagon}}; H --> I[/Input/];
```

## usual 26-sequence

```mermaid
sequenceDiagram
    participant U as User
    participant A as App
    participant S as Server
    U->>A: open list
    A->>S: ask for items
    S-->>A: 12 items
    A-->>U: show list
    U->>U: think
    U->>A: delete one
    A-xS: delete (no network)
```

## usual 27-sequence-blocks

```mermaid
sequenceDiagram
    actor M as Mia
    participant D as Door
    participant L as Lamp
    M->>D: open
    activate D
    D-->>M: ok
    deactivate D
    alt it is dark
        M->>L: switch on
        L-->>M: light
    else it is bright
        Note over M,L: nothing to do
    end
    loop every hour
        M->>L: still needed?
    end
```

## usual 28-style-lines

```mermaid
graph TD
    A[Now] --> B[Next]
    B --> C[Later]
    style A fill:#f9f,stroke:#333,stroke-width:4px
    classDef red fill:#ff0000,color:#ffffff
    class C red
```

## usual 29-plain-ids

```mermaid
graph LR
    Sun --> Water --> Cloud --> Rain
    Rain --> River --> Water
    Rain -.-> Garden
```

## usual 30-cross-links10

```mermaid
graph TD
    A[Kai] --> D[Kitchen]
    A --> E[Budget]
    B[Lea] --> D
    B --> F[Music]
    C[Noah] --> E
    C --> F
    C --> G[Invites]
    D --> H[Party]
    E --> H
    F --> H
    G --> H
    H --> I[Clean up]
    H -->|thanks| G
```
