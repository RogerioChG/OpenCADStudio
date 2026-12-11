---
summary: Abre o Gerenciador de Projeto Elétrico.
related: AENEWPROJECT, AEOPENPROJECT, AESAVEPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AEPROJECT ou use Gerenciador de Projeto na aba Elétrica.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Exibe o painel do projeto ativo, ou as ações de criar/abrir e a lista de projetos recentes.

## Limites

- As páginas Folhas, Funções planejadas e Tarefas pendentes pertencem ao projeto ativo.
- Selecione uma folha para propriedades, ordem e remoção; dê duplo clique para abrir. O filtro consulta número, descrição e caminho.
- O painel inclui pastas declaradas mesmo vazias. Selecionar uma folha solicita detalhes e prévia: miniatura do desenho quando disponível ou representação dos fios/símbolos elétricos. A conferência visual permanece pendente.
- O painel mostra tarefas não concluídas; clicar em uma solicita recuperação, cujo resultado depende do tipo de tarefa.

## Automação (em desenvolvimento)

- Na rota de controle em desenvolvimento, a operação state expõe electrical_project com enabled, epoch, busy, manifest, tasks, functions e form. Sem a feature, enabled é false.
- A operação action, com name=electrical_project, exige o epoch lido do estado e uma action: field (field e value), page (page), submit, cancel, select/open/function/recover (id). As chaves dos campos vêm de form.fields; page seleciona uma aba do formulário.
- Epoch desatualizado e projeto ocupado são recusados; leia o estado novamente depois de uma operação assíncrona. A aceitação de uma ação não equivale à conclusão da alteração persistida.
- Esta descrição é obtida por inspeção do contrato de controle atual, sem execução de automação F1 nesta entrega. Use o envelope/autenticação normais da interface de controle; não há comando de projeto independente chamado electrical_project na linha de comando.
