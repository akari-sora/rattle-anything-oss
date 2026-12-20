# 範圍比較與第一個實證關卡

[English](scope-and-first-gate.md) | [繁體中文](scope-and-first-gate.zh-TW.md)

比較基準：本專案 0.2.1（`729abf7`）及 [fatihuzuntas/rattle-anything 的快照](https://github.com/fatihuzuntas/rattle-anything/tree/8eb2cd5af8343a1ffa04946ac6a9097a8de0cb7b)。這是範圍對照，不是對方工具的實測。

| | 本專案 | 同名專案 |
| --- | --- | --- |
| 錄製 | 讀入 Rust Anything 6.3.0 的錄製與清單，不重做錄製器 | 自己錄 Python／JSONL 外部程式；有小型域窮舉與自動事後取樣 |
| 移植單元 | 一個單元可有多個函式；有 C、Python、TS 的案例，以及獨立的 CLI 重放範例 | 一次一個純函式；1–3 個 unsigned 整數或布林參數 |
| 資料 | 包含 signed、浮點、文字、UTF-16、位元組、可省略值與陣列；物件、字典未支援 | 不支援 signed、文字或集合 |
| 驗證 | 已有安全建置＋既有錄製重放的流程；可餵額外錄製；合約層尚未實作 | 候選合約推導、人工接受、合約驗證流程；文件明載真證明仍待工具鏈 |

主線是 **Rust Anything 錄製 → 多函式 Rattle 重放**，不另做候選合約推導或合約編輯器。兩邊都有重放和檢查，不能只靠這兩點區隔。

## 2026-12-20 實測：真 Rattle 安全性建置與回放

- 專案版本：`4f303394427f1ba574851a4ad2e695e02d8fc7ca`。
- Rattle 版本：[`3237c1496bb7566637d2bacf51c67d8c984d4e56`](https://github.com/anthropics/rattle/commit/3237c1496bb7566637d2bacf51c67d8c984d4e56)。
- 編譯器 SHA-256：`f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0`。
- 在 x86-64 Linux 的 16 GiB Codex Cloud 環境完成 Stage 0–5 自舉；三組範例以同一編譯器循序跑過獨立關卡，建置與回放皆 exit 0，無 OOM。Python 與 TypeScript 各自逼近記憶體上限，這不是通用的最低規格。
- 沒有修改候選、錄製或預期值，也沒有用 `rustc` 代打。

| 範例 | 函式別符合筆數 | 合計 |
| --- | --- | ---: |
| C | Adler-32 211、FNV-1a 211、clamp 224、gcd 154、mean3 226 | 1,026 / 1,026 |
| Python | chunk 209、page_count 154、mean 205 | 568 / 568 |
| TypeScript | shout 223、initials 223 | 446 / 446 |
| **合計** | **10 個函式** | **2,040 / 2,040** |

Python 另外有 689 筆屬於原先未移植的函式，未執行，也不算在 2,040 筆內。整支 CLI 的 54 筆與 Python 額外錄製的 1,362 筆仍只是先前的替身結果，不計入真 Rattle 驗收。

安全性建置通過，且已執行案例的輸出一致；不代表全輸入等價、不 panic、必定終止或證明了業務合約。報告與原始回放收據另存，未納入此 repo。

## 重新驗收：C 範例

在已有 Rattle bootstrap 成品的可信 x86-64 Linux 測試機上，使用本專案 checkout、乾淨的 Rattle checkout 與獨立工作目錄：

```sh
work=$(mktemp -d)
bash scripts/first-rattle-build.sh "$HOME/rattle" "$work/c-checksum"
```

回報本專案及 Rattle commit、`first-build.log` 和同一次執行的 `.rattle-anything/gate.json`：

- 確認真 Rattle 的 Bazel 建置 exit 0，使用可信任的工具鏈；記錄 Rattle commit、compiler SHA-256 和 binary SHA-256。
- 同一次 gate 的重放預期 **1026/1026**、五個函式都有案例；再獨立確認 Python 568 筆與 TS 446 筆。
- 分開寫建置、重放及合約結果。`rustc` 代打、假的 Bazel、`--nobuild` 都不算真 Rattle；即使真 gate 過關，也沒有證明與原程式對所有輸入等價。
- 若失敗，保留第一個失敗階段與 log；不能把舊執行檔或舊的成功 receipt 當成這次通過。
