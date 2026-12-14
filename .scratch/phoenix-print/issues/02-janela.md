# 02: Capturar a janela pela bandeja e por Alt + Print Screen

Status: ready-for-agent
Execução: implemented
Blocked by: 01

Fonte: [spec](../spec.md), histórias 1–3, 11–25.

## Entrega e aceite

Executável residente, instância única, atalhos seletivos e saída limpa. Publicar apenas a janela correta no clipboard e salvar PNG idêntico. Validar foco, isolamento, geometria, falhas e transparência no Windows.

## Evidências

952dfc5692: integração Win32 com janela controlada e duas capturas, testes de imagem e Clippy aprovados. Conclusão depende de validação integrada.
