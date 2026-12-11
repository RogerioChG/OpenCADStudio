---
summary: Edita propriedades e padrões do projeto no manifesto .ocep.
related: AESHEETPROPERTIES, AEPROPERTIES, AESETUPTITLEBLOCK
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Abra AEPROJECTPROPERTIES, escolha a aba, edite os campos e aplique.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Configurações do projeto** | Nome, descrição e pastas separadas por ponto e vírgula. |
| **Componentes** | Formato da tag (inicial %F%N) e escala do símbolo (1). |
| **Números de fio** | Formato (%N) e número inicial (1). |
| **Referências cruzadas** | Formato (%S-%N). |
| **Estilos** | Norma (IEC). |
| **Formato do desenho** | Espaçamento entre degraus (20) e largura da escada (200). |

## Resultado

Grava os padrões e metadados no manifesto através de uma tarefa de atualização recuperável.

## Limites

- Campo de padrão vazio remove o valor do projeto. Cada folha pode ter substituições em AESHEETPROPERTIES.
- Salvar padrões não comprova atualização automática de todas as entidades e blocos WD_M já existentes; a propagação depende da integração F1.
- Não muda os caminhos do banco lógico ou do índice durante edição.
- AEPROPERTIES continua sendo o diálogo do desenho; não é sinônimo deste comando.
