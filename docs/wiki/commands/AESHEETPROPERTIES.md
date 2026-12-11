---
summary: Edita metadados e substituições de uma folha selecionada do projeto.
related: AEPROJECTPROPERTIES, AEPROPERTIES, AEPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Selecione uma folha no Gerenciador e execute AESHEETPROPERTIES; edite e aplique.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Configurações do projeto** | Número da folha, número do desenho, descrição, pasta, seção e subseção. |
| **Componentes** | Substituição do formato da tag. |
| **Números de fio** | Substituição do formato de fio. |
| **Referências cruzadas** | Substituição do formato da referência. |
| **Estilos** | Substituição da norma. |
| **Formato do desenho** | Substituição do espaçamento entre degraus. |

## Resultado

Grava os metadados e as substituições da folha no manifesto.

## Limites

- Valor de substituição vazio usa o padrão do projeto; número e caminho da folha devem permanecer válidos e únicos.
- A rota não renomeia fisicamente o arquivo de desenho ao editar número/descrição.
- Salvar os metadados não equivale a atualizar automaticamente todas as entidades do desenho.
- AEPROPERTIES edita os valores WD_M do documento da aba e possui escopo diferente.
