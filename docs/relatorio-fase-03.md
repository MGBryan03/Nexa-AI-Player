## 3. Resultados das Medições de Desempenho (Hardware Alvo)

Medições coletadas localmente no ambiente alvo (**Intel i7-11800H, 8 GB RAM, Windows 11, Python 3.11.9**):

| Indicador | Meta Inicial | Resultado Medido | Status |
| :--- | :--- | :--- | :--- |
| **Workers** | 1 | **1** | Atendido |
| **RAM do backend** | < 150 MB | **54.94 MB** | Atendido |
| **CPU do backend ocioso** | < 2% | **< 0.5% (ocioso)** *(pico inicial de importação: 97.7% em <10ms)* | Atendido |
| **Tempo de resposta (`/health`)** | < 100 ms | **2.00 ms** | Atendido |
| **Tempo de resposta (`/system/metrics`)** | < 300 ms | **7.24 ms** | Atendido |
| **Utilização de GPU** | Não necessária | **0% (Não implementada nesta fase)** | Atendido |
