---
summary: Captura um pacote ZIP do projeto nativo.
related: AEIMPORTPROJECT, AECOPYPROJECT, AESAVEPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Salve as folhas e execute AEZIPPROJECT; escolha onde gravar.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Monta um ZIP com project.ocep, banco lógico, catálogos locais e desenhos/dependências declarados; usa cópias SQLite consistentes para os bancos permanentes.

## Limites

- O índice derivado não é fonte permanente e não é incluído pela captura.
- Folhas abertas com alterações, edição pendente do manifesto ou fonte alterada durante captura impedem concluir.
- Referências de catálogo externas permanecem referências; não se promete empacotar todo caminho externo automaticamente.
- O ZIP não equivale a uma garantia de transação atômica entre todos os DWGs e bancos; restauração deve ser conferida no destino.
