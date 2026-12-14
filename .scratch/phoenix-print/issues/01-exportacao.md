# 01: Recortar e exportar PNG fiel

Status: ready-for-agent
Execução: done
Blocked by: Nenhum

Fonte: [spec](../spec.md), histórias 7–8, 13–18.

## Entrega e aceite

Verificar imagens controladas de ponta a ponta até o PNG decodificado, incluindo coordenadas negativas, stride, DPI, alfa e curvas sem perda de conteúdo.

## Evidências

b89f4b16ef, 3dad81e3b2, 04c83931ca e 04e9de09ff: seis testes de imagem em release, integração nativa e Clippy aprovados. Inclui recorte de 1 px nas extremidades, escalas de 100% a 200%, proteção do alfa parcial e sombras residuais.
