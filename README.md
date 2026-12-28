<div align="center">

<img src="assets/icon.png" alt="QR Gen Icon" width="144" height="144" />

# QR Gen — Gerador de QR Code

**Gerador de QR Code rápido, leve e 100% offline para Windows.**

Escrito em Rust puro com **Win32 + DWM + Direct2D + DirectWrite** (~1,6 MB de executável, zero dependências externas, baixíssimo uso de RAM).

<br />

![Galeria de 12 tipos de QR Code e prévia SVG ao vivo no QR Gen](assets/demo-gallery-generate.gif)

</div>

---

## Recursos

- **Visual do Windows 11:** acompanha o tema claro ou escuro, a cor de destaque e o fundo Mica do Windows. Botões, cards e campos também funcionam pelo teclado (`Tab`, `Enter`, `Espaço` e `Esc`). No Windows 10, o fundo é liso.
- **Leitura de QR Code (`Ler QR Code`):**
  - Tela dedicada com opções de **Selecionar Área** (captura multi-monitor da tela com arraste), **Usar Câmera** (leitura ao vivo pela webcam), **Abrir Arquivo** (`PNG`, `JPG`, `BMP`, `WebP`, `GIF`) e **Colar imagem** da área de transferência (**`Ctrl+V`**).
  - **Câmera com privacidade:** só liga quando você clica e desliga ao ler um código, parar, sair da tela, minimizar ou ocultar o app. As imagens são processadas na memória do computador, sem gravação nem envio. Com mais de uma câmera, um seletor permite trocar, e o app lembra a última escolhida. Câmeras virtuais, como a do OBS, também funcionam.
  - Exibe o conteúdo decodificado com opções de **Copiar** (inclusive trecho selecionado), **Salvar** em texto e ações inteligentes diretas conforme o formato detectado: **Links** (*Abrir no navegador*), **Telefone** (*Ligar*), **Wi-Fi** (*Adicionar Wi-Fi* direto no Windows), **E-mail**, **SMS**, **Mapa/GPS**, **Contato (`.vcf`)**, **Evento (`.ics`)** e **PIX**.
- **Galeria personalizável com card `Outros` fixo e reordenação animada:**
  - Tela inicial com os cards principais (**Ler QR Code**, **URL / Link**, **Wi-Fi**, **Contato**, **Texto**, **PIX**, **WhatsApp** e **Outros** fixo ao final).
  - **E-mail**, **Telefone**, **SMS**, **Localização**, **Evento** e **2FA / TOTP** ficam organizados em **Outros** — passe o mouse sobre qualquer card para revelar o ícone com tooltip explicativo (**Mover para Outros** / **Exibir na lista principal**).
  - **Arraste e solte para reordenar:** segure e arraste os cards (mantendo **Outros** sempre ao final) com animação fluida de movimento e salvamento automático da ordem e visibilidade.
- **Galeria com 12 tipos de QR Code em cards:**
  - **URL / Link (`HTTPS`)**: prefixo `https://` automático quando omitido.
  - **Wi-Fi (`WIFI`)**: SSID, senha (com botão de mostrar/ocultar), segurança (`WPA/WPA2`, `WPA3`, `WEP`, `Aberta`) e rede oculta.
  - **Contato (`vCard 3.0`)**: nome, sobrenome, telefone, e-mail, empresa, cargo e site.
  - **Texto (`TEXTO`)**: texto livre multilinha em UTF-8.
  - **PIX (`BR Code`)**: cobrança estática oficial EMVCo do Banco Central com cálculo automático de **CRC-16/CCITT-FALSE**.
  - **WhatsApp (`wa.me`)**: número com DDI/DDD e mensagem inicial pré-preenchida.
  - **E-mail (`mailto:`)**: destinatário, assunto e corpo da mensagem.
  - **Telefone (`tel:`)**: discagem direta.
  - **SMS (`SMSTO:`)**: número de destino e texto pronto.
  - **Localização (`geo:`)**: latitude, longitude e nome do local.
  - **Evento (`VEVENT`)**: compromisso iCalendar com início, fim, local e descrição.
  - **2FA / TOTP (`otpauth://`)**: serviço, conta, chave secreta Base32, dígitos (`6`/`8`) e período (`30s`/`60s`).
- **Prévia vetorial ao vivo (estilo SVG):**
  - Renderização instantânea em Direct2D sem frestas subpixel, acompanhada de nível de correção (`L`, `M`, `Q`, `H`), margem configurável (`2`, `4`, `6` módulos), seletor de cor nativo (`ChooseColorW`), paletas rápidas e alerta de baixo contraste.
- **Exportação completa (`SVG`, `PNG`, `JPG` e Área de Transferência):**
  - Diálogos modernos de arquivo do Windows (`IFileSaveDialog` / `IFileOpenDialog`), totalmente compatíveis com pastas locais e pastas sincronizadas em nuvem (**OneDrive**, Google Drive, etc.).
  - **Salvar SVG**: gera `<svg>` otimizado com agrupamento horizontal de módulos (run-length `<path>`) e opção de fundo transparente.
  - **Copiar código `<svg>`** ou **Copiar texto/payload** com um clique.
  - **Salvar PNG / Salvar JPG / Copiar imagem** (copia simultaneamente `CF_DIB` e formato `PNG` para máxima compatibilidade no Windows):
    - Exibe **tamanhos sugeridos** (`256`, `512`, `1024`, `2048`, `4096 px`) e campo de **tamanho personalizado**, **limitado ao tamanho mínimo necessário** calculado dinamicamente a partir da quantidade de módulos do conteúdo (`(módulos + 2 × margem) × 4 px`) para garantir leitura perfeita.
- **100% Offline por padrão + Bandeja do sistema (System Tray):**
  - Nenhuma conexão de rede automática e nenhum dado sai da sua máquina.
  - O atualizador via GitHub Releases vem **desativado por padrão** — você pode verificar manualmente ou ativar a verificação automática pelo **Menu ☰** da janela principal ou pelo ícone na **systray** (com validação `SHA-256` contra `SHA256SUMS.txt`).
  - Suporte opcional a manter na bandeja ao fechar e iniciar com o Windows (`--tray`), com proteção de instância única.

---

## Exportação SVG, PNG, JPG e Validação de Tamanho Mínimo

<div align="center">

![Seletor de tamanhos sugeridos, personalizado e trava de tamanho mínimo](assets/demo-export-sizes.gif)

</div>

- **SVG vetorial otimizado:** gera arquivos `<svg>` leves com agrupamento horizontal de módulos (`<path>` sem emendas subpixel) e opção de fundo transparente.
- **Tamanhos sugeridos e personalizado com trava de mínimo legível:** ao salvar em **PNG**, **JPG** ou **Copiar imagem** (`CF_DIB` + `PNG` simultâneos para a área de transferência), o seletor calcula dinamicamente o tamanho mínimo necessário para a densidade do QR Code atual (`(módulos + 2 × margem) × 4 px`), impedindo exportações ilegíveis abaixo do mínimo.

---

## 100% Offline, Bandeja do Sistema e Atualizações Opcionais

<div align="center">

![Modo 100% offline, ícone na bandeja e ativação opcional de atualizações](assets/demo-offline-tray.gif)

</div>

- **100% offline por padrão:** nenhuma requisição de rede automática ao iniciar ou gerar códigos.
- **Bandeja do sistema (System Tray):** oculte a janela quando quiser (ou configure para manter na bandeja ao fechar e iniciar com o Windows com `--tray`).
- **Atualizador opcional pelo GitHub Releases:** vem **desativado por padrão**; ative pelo **Menu ☰** da janela ou pelo menu da bandeja para verificar atualizações em segundo plano com validação **`SHA-256`**.

---

## Download e Instalação

A cada release publicada (tag `v*`), o GitHub Actions gera automaticamente:
- **Instalador Windows (`qr-gen-setup-x64.exe`):** instala por usuário (sem exigir admin), com opção de iniciar com o Windows e atualização silenciosa.
- **Executável Portátil (`qr-gen-portable-x64.exe`):** pronto para rodar de qualquer pasta, com auto-atualização no próprio arquivo.
- **`SHA256SUMS.txt`:** hashes SHA-256 para validação de integridade.

---

## ⚠️ Problemas Conhecidos

### Erro ao salvar em Documentos / Imagens / Área de Trabalho (Acesso Controlado a Pastas)

Se o **Acesso Controlado a Pastas** (proteção contra ransomware do Windows Defender) estiver ativo, o Windows bloqueia o QR Gen de gravar nas pastas protegidas, inclusive quando estão no OneDrive. Nesse caso aparece um erro enganoso, como *"Arquivo não encontrado"* ou *"O sistema não pode encontrar o arquivo especificado"*.

Para confirmar, veja o Visualizador de Eventos em `Microsoft-Windows-Windows Defender/Operational`, Event ID `1123`.

Para resolver, escolha uma das opções:

1. **Pela interface:** Segurança do Windows → Proteção contra vírus e ameaças → Gerenciar proteção contra ransomware → **Permitir um app por meio de Acesso a pastas controladas** → **Adicionar um aplicativo permitido** → *Aplicativos bloqueados recentemente*.
2. **Pelo PowerShell (como Administrador):**

   ```powershell
   Add-MpPreference -ControlledFolderAccessAllowedApplications "$env:LOCALAPPDATA\Programs\QrGen\qr-gen.exe"
   ```

   Para desfazer:

   ```powershell
   Remove-MpPreference -ControlledFolderAccessAllowedApplications "$env:LOCALAPPDATA\Programs\QrGen\qr-gen.exe"
   ```

   > **Atenção:** rode o comando na conta do usuário que instalou o QR Gen. Se abrir o PowerShell como Administrador com **outra** conta, `$env:LOCALAPPDATA` aponta para a pasta dessa outra conta. Nesse caso, escreva o caminho completo, por exemplo `C:\Users\<seu-usuário>\AppData\Local\Programs\QrGen\qr-gen.exe`.

3. **Ou** salve em uma pasta não protegida (por exemplo, `Downloads` ou outra unidade).

> [!NOTE]
> A permissão vale apenas para o **caminho exato** do executável. O caminho acima é o padrão do instalador (`qr-gen-setup-x64.exe`). A versão portátil (`qr-gen-portable-x64.exe`, na pasta onde você a guardou), o build de desenvolvimento (`target\release\qr-gen.exe`) e uma instalação em outra pasta precisam ser liberados **separadamente**, cada um com o seu caminho completo.

---

## Como compilar

Requisitos: [Rust](https://rustup.rs/) (toolchain `x86_64-pc-windows-msvc`) no Windows 10 ou Windows 11.

```powershell
# Compilar executável otimizado
cargo build --release
```

O executável final será gerado em:

```text
target\release\qr-gen.exe
```

## Testes

O projeto inclui testes automatizados que validam a geração e o escape de todos os 12 tipos de payload (incluindo vetor oficial do BR Code PIX com CRC-16), geração de SVG opaco e transparente, cálculo de tamanho mínimo dinâmico para conteúdos densos, decodificação ponta a ponta via `rqrr` de imagens PNG e JPG (no tamanho mínimo e personalizado) e o módulo de atualização (`semver` / `SHA-256`):

```powershell
cargo test
```

Com uma webcam conectada, este teste opcional liga a câmera por alguns segundos e mostra apenas medidas (resolução e quadros por segundo):

```powershell
cargo test real_camera -- --ignored --nocapture
```

## Estrutura do projeto

```text
├── .github/workflows/
│   └── release.yml        # Build automático do portátil, instalador e GitHub Release
├── installer/
│   └── setup.iss          # Script Inno Setup do instalador Windows
├── assets/
│   ├── app.ico                    # Ícone multi-resolução embutido no .exe
│   ├── icon.svg                   # Desenho original do ícone
│   ├── icon.png                   # Ícone 256×256 para documentação
│   ├── demo-gallery-generate.gif  # Demonstração da galeria de 12 cards e geração SVG ao vivo
│   ├── demo-export-sizes.gif      # Demonstração da exportação PNG/JPG/cópia e trava de mínimo
│   └── demo-offline-tray.gif      # Demonstração do modo 100% offline, systray e updater opcional
├── scripts/
│   └── generate-icon.ps1  # Gera app.ico e icon.png a partir do desenho do ícone
├── src/
│   ├── main.rs            # Ponto de entrada, DPI PerMonitorV2, COM e instância única
│   ├── payload.rs         # Builders e validação dos 12 tipos de QR Code (PIX CRC16, vCard, Wi-Fi, etc.)
│   ├── qr_render.rs       # Geração de matriz QR, SVG otimizado, tamanho mínimo e rasterização
│   ├── qr_read.rs         # Decodificação (arquivo/captura/clipboard) e parser + ações inteligentes
│   ├── camera.rs          # Captura da webcam (Media Foundation) e leitura ao vivo em segundo plano
│   ├── camera_dshow.rs    # Câmeras virtuais via DirectShow (OBS Virtual Camera e similares)
│   ├── capture.rs         # Overlay multi-monitor de captura de área da tela
│   ├── export.rs          # Salvar SVG/PNG/JPG e copiar imagem (CF_DIB + PNG) / código SVG
│   ├── fluent.rs          # Visual do Windows 11: tema, Mica, desenho, controles, foco e teclado
│   ├── d2d_ui.rs          # Desenho dos módulos do QR e da imagem da câmera em Direct2D
│   ├── size_dialog.rs     # Diálogo de tamanhos sugeridos/personalizados com trava de tamanho mínimo
│   ├── app_window.rs      # Janela principal: estado, eventos e ações
│   ├── app_window/view.rs # Janela principal: layout e desenho (galeria, Outros, leitor e gerador)
│   ├── tray.rs            # Ícone na bandeja do sistema, menu compartilhado e ciclo de vida
│   ├── dialog.rs          # Janelas "Sobre" e "Atualizações"
│   ├── updater.rs         # Verificador/instalador via GitHub Releases + WinHTTP + SHA-256 + config UI
│   └── win_util.rs        # Diálogos COM (OneDrive-safe), clipboard, ChooseColorW e ícones
├── app.manifest           # Manifesto Common-Controls v6 + PerMonitorV2
├── build.rs               # Incorporação do ícone, manifesto e metadados de build
└── Cargo.toml             # Dependências e perfil release otimizado para tamanho
```
