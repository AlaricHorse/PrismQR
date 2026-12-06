
# 💎 PrismQR

![Plataforma](https://img.shields.io/badge/Plataforma-Windows-0078D6?style=for-the-badge&logo=windows&logoColor=white)
![Rust](https://img.shields.io/badge/Feito%20em-Rust-000000?style=for-the-badge&logo=rust&logoColor=white)
![Versão](https://img.shields.io/badge/Versão-2.0.0-862AFF?style=for-the-badge)

Gerador portátil de **QR Codes em lote em Alta Definição (1200×1200 PNG)** com logo central, interface moderna e foco em velocidade. Desenvolvido em **Rust** para rodar sem instalador e com consumo mínimo de memória. ⚡🦀

---

## 📥 Download e Como Usar

1. Acesse a aba **[Releases](https://github.com/AlaricHorse/PrismQR/releases/latest)** e baixe o arquivo **`PrismQR.exe`**.

2. Abra o programa diretamente — **não precisa instalar**.

3. Na barra lateral esquerda, selecione a **Logo Central** e a **Pasta Destino**.

4. Na área principal, cole sua lista seguindo o padrão **`LINK`** + **`ESPAÇO`** + **`NOME`** (um item por linha):

```text
https://meusite.com/certificado-01 Maria Silva

https://meusite.com/certificado-02 Joao Pedro

https://meusite.com/certificado-03 Ana Beatriz
```

> 💡 **Dica:** links sem `https://` são corrigidos automaticamente ao gerar, e o texto após o espaço vira o nome do arquivo `.png`.

5. Clique em **GERAR QR CODES** e acompanhe o progresso.

---

## ✨ Principais Recursos

* **Motor HD Paralelo:** gera dezenas ou centenas de QR Codes simultaneamente usando múltiplos núcleos do processador, com estilo *Pérolas HD* e âncoras arredondadas.
* **Logo Central Adaptativa:** redimensiona automaticamente a marca no centro com moldura branca de proteção e correção de erro nível **H** (alta resistência de leitura).
* **Validação em Tempo Real:** editor numerado que destaca linhas incorretas, corrige links sem `https://` automaticamente e evita sobrescrever arquivos com o mesmo nome.
* **Autosave e Recuperação:** salva sua fila de links a cada 10 segundos e oferece restauração automática na próxima abertura.
* **Interface Limpa:** alternância suave entre **Tema Escuro** e **Tema Claro**, janela customizada e confirmação de pasta antes do primeiro lote da sessão.
* **Atualização Automática:** verifica novas versões nas *Releases* do GitHub, exibe as novidades e atualiza o executável portátil com reinício automático.

---

## 🔒 Privacidade

* Nenhum link colado na fila, nome de arquivo gerado ou caminho pessoal (`C:\Users\***`) é enviado para servidores externos.
* As configurações ficam salvas localmente em `%APPDATA%\AlaricH\PrismQR\config`.
* Em caso de falha técnica, apenas o diagnóstico anônimo com o código de erro é registrado.

---

## 🏷️ Catálogo de Códigos de Erro

Caso ocorra alguma falha técnica, o PrismQR exibe um código de referência para agilizar o suporte:

| Prefixo | Módulo | Códigos | Descrição |
| :--- | :--- | :--- | :--- |
| **`A`** | Arquivos & Disco | `A01`–`A03` | Gravação de configurações, autosave ou acesso à pasta destino |
| **`L`** | Logo Central | `L01`–`L02` | Imagem incompatível/corrompida ou erro ao preparar o buffer HD |
| **`Q`** | Motor de QR HD | `Q01`–`Q04` | URL acima do limite do QR, memória insuficiente, gravação PNG ou thread |
| **`U`** | Atualizador | `U01`–`U03` | Consulta ao GitHub, download/integridade ou substituição do `.exe` |
| **`Z`** | Sistema / Fatal | `Z01`–`Z02` | Fechamento inesperado capturado automaticamente |

---

## 🛠️ Compilando do Código-Fonte

Pré-requisito: [Rust Stable](https://rustup.rs/) instalado.

```bash
git clone https://github.com/AlaricHorse/PrismQR.git
cd PrismQR
cargo build --release
```

O executável portátil otimizado será gerado em `target/release/`.

---

## 🐴 Autor

Feito em Rust por **[AlaricHorse](https://github.com/AlaricHorse)**.
