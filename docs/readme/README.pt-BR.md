<p align="center">
  <a href="../../README.md">English</a> ·
  <a href="README.pt-BR.md">Português (Brasil)</a>
</p>

<p align="center"><img src="../../assets/logo.svg" width="112" alt="Logotipo do OpenCAD"></p>
<h1 align="center">OpenCAD</h1>
<p align="center">Desenho 2D e modelagem 3D de código aberto para o desktop, com abas de Elétrica e Mecânica. Desenvolvido em Rust.</p>

<p align="center">
  <a href="../../LICENSE"><img alt="Licença GPL-3.0" src="https://img.shields.io/github/license/RogerioChG/OpenCAD"></a>
</p>

## Visão geral

O OpenCAD (OCD) é um aplicativo de CAD para desktop, voltado a desenho técnico, montagem de layouts e modelagem de sólidos. Ele lê e grava desenhos DWG e DXF de forma nativa e acrescenta duas abas de disciplina sobre o núcleo de CAD de uso geral:

- **Elétrica** — desenho de esquemas elétricos no estilo do AutoCAD Electrical: projetos, folhas, componentes, fios, diagramas ladder, referências cruzadas e relatórios.
- **Mecânica** — ferramentas de desenho mecânico, com identidade de peças e lista de materiais.

O OpenCAD é um fork do [OpenCADStudio](https://github.com/HakanSeven12/OpenCADStudio), de HakanSeven12; veja os [Créditos](#créditos).

O projeto está em desenvolvimento ativo. Mantenha cópias de segurança dos desenhos importantes de produção e relate problemas reproduzíveis nas [Issues do GitHub](https://github.com/RogerioChG/OpenCAD/issues).

## Plataformas

- **Linux** — a plataforma suportada hoje (versões em AppImage e compilação a partir do código-fonte).
- **Windows** — previsto para depois. Os arquivos de empacotamento ficam no repositório (`packaging/windows/`), mas ainda não há versão publicada.

## Destaques

- **Fluxo de desenho nativo** — abra, edite, recupere e salve arquivos DWG e DXF sem serviço de conversão.
- **Desenho 2D preciso** — linhas, polilinhas, curvas, splines, hachuras, snaps a objetos, rastreamento, camadas, blocos e referências externas.
- **Ferramentas de documentação** — textos, cotas, linhas de chamada, tolerâncias, tabelas, espaço do modelo, espaço do papel, viewports e estilos de plotagem.
- **Modelagem 3D com kernel** — sólidos primitivos, extrusão, revolução, varredura, loft, operações booleanas e tesselação de entidades ACIS.
- **Renderização em GPU** — viewports 2D e 3D aceleradas pelo `wgpu`, com câmeras ortográfica e em perspectiva.
- **Fluxos extensíveis** — plugins nativos, scripts de comandos, conversão sem interface e uma API de automação em JSON por linha.

## Fluxos de arquivos

| Formato ou fluxo | Suporte |
| --- | --- |
| DWG | Leitura e gravação; versões de gravação de R14 a 2018 |
| DXF | Leitura e gravação; versões de gravação de R14 a 2018 |
| BAK / SV$ | Abre cópias de segurança e arquivos de salvamento automático |
| OBJ | Importa malhas de polígonos |
| SVG / SVGZ | Importa formas vetoriais como bloco (`SVGIN` ou `IMPORT`) |
| LandXML | Importa pontos de levantamento `CgPoint` |
| STL | Exporta malhas 3D |
| STEP AP203 / AP214 / AP242 | Importa sólidos B-rep; exporta sólidos como B-reps exatos |
| PDF | Plota layouts e geometria selecionada |
| CSV | Extrai dados de propriedades das entidades |
| CTB / STB | Carrega e edita tabelas de estilos de plotagem |

## Instalação (Linux)

Baixe o AppImage na [página de versões](https://github.com/RogerioChG/OpenCAD/releases), torne-o executável e execute:

```bash
chmod +x OpenCADStudio-*-linux-x86_64.AppImage
./OpenCADStudio-*-linux-x86_64.AppImage
```

Se ainda não houver versão publicada, compile a partir do código-fonte, como descrito abaixo.

## Idiomas

A interface segue o idioma do sistema ou pode ser trocada nas configurações do aplicativo. Há dois idiomas: inglês e português do Brasil.

## Compilar a partir do código-fonte (Linux)

Requisitos:

- Git
- Toolchain estável atual do Rust
- Bibliotecas de desenvolvimento de gráficos e fontes

No Ubuntu ou Debian, instale as dependências nativas com:

```bash
sudo apt update
sudo apt install libgl1-mesa-dev libx11-dev libxcursor-dev libxi-dev \
  libxrandr-dev libxkbcommon-dev libwayland-dev libfontconfig1-dev \
  libfreetype6-dev
```

Depois compile e execute (os recursos de projeto da Elétrica exigem `--features electrical-project`):

```bash
git clone https://github.com/RogerioChG/OpenCAD.git
cd OpenCAD
cargo build --release --features electrical-project --bin OpenCADStudio
cargo run --release --features electrical-project --bin OpenCADStudio
```

O binário fica em `target/release/OpenCADStudio`. O binário e as crates mantêm o nome `OpenCADStudio`, herdado do projeto original.

Para gerar um executável local de teste (sem empacotar um AppImage), use o script auxiliar:

```bash
scripts/build-test-executable.sh [pasta-de-saida]
```

Ele compila em modo release com o recurso `electrical-project` (mude com `OCD_FEATURES`) e grava `OpenCAD-teste`, mais um arquivo `.txt` com o commit, os recursos e o SHA-256, em `../dist` por padrão.

## Automação

O binário oferece conversão de uma só vez, um servidor persistente sem interface e um endpoint MCP neutro de cliente para aplicativos de IA:

```bash
OpenCADStudio --export entrada.dwg saida.dxf
OpenCADStudio --export entrada-r12.dxf saida.dwg --target-version R14
OpenCADStudio --serve
OpenCADStudio --serve --port 4242
OpenCADStudio --mcp
```

O servidor de automação troca um objeto JSON por linha pela entrada/saída padrão ou por um socket TCP local. O endpoint MCP expõe o editor em execução pelas mesmas ferramentas a todo cliente compatível. Para conectar um cliente, configure-o para iniciar `OpenCADStudio --mcp`. Veja o [guia de controle por MCP](../automation/README.md).

## Plugins

Os plugins rodam em processos separados e se comunicam com o aplicativo pela API de plugins versionada.

- [Arquitetura de plugins](../plugin-architecture.md)
- [Modelo de plugin](../plugin-template/README.md)
- [Registro de plugins](../../plugins/README.md)

## Documentação do projeto

- [API de automação](../automation/README.md)
- [Arquitetura de plugins](../plugin-architecture.md)
- [Pipeline de tesselação](../tessellation.md)
- [Política de segurança](../../SECURITY.md)

## Contribuição

Relatos de erros, pull requests focados, traduções e melhorias na documentação são bem-vindos.

- Procure nas [issues](https://github.com/RogerioChG/OpenCAD/issues) antes de abrir um novo relato.
- Relate vulnerabilidades em particular, seguindo a [política de segurança](../../SECURITY.md).

As traduções do aplicativo ficam em `locales/*/opencadstudio.ftl`; os rótulos de origem são mapeados em `crates/ocs_base/src/locale_catalog.rs`. Depois de editar traduções, execute `python3 scripts/export-locales.py` e valide com `python3 scripts/test_locales.py` e `cargo test --lib i18n::tests`.

## Créditos

O OpenCAD é um fork do [OpenCADStudio](https://github.com/HakanSeven12/OpenCADStudio), criado por HakanSeven12 e seus colaboradores. O núcleo de desenho, o suporte a DWG/DXF, o renderizador e a maior parte dos comandos vêm desse projeto. Obrigado aos autores originais.

## Licença

O OpenCAD é distribuído sob a [Licença Pública Geral GNU v3.0](../../LICENSE), a mesma licença do projeto original.
