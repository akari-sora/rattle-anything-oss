# Handoff

[English](HANDOFF.md) | [繁體中文](HANDOFF.zh-TW.md)

原交接寫於 2026-12-19（UTC），下方保留當時的實驗與設定。接手先看 2026-12-20 的實測更新，再看舊紀錄。

工具的用法在 [README.zh-TW.md](README.zh-TW.md)，agent 的工作流程在 `skills/rattle-anything/SKILL.md`。這份只講交接需要的事。

## 最新交接：2026-12-20 真 Rattle 回放完成

自舉與第一級關卡已完成，不必為下一步從頭跑一次。C 1,026、Python 568、TypeScript 446，共 2,040 筆全對；Python 原有 689 筆跳過不計。這不是全輸入等價或業務合約證明。版本、雜湊和重驗方式見[實測紀錄](docs/scope-and-first-gate.zh-TW.md)。

下一個試點：挑一個可離線重置的小型 HTTP 服務，從原程式錄下請求、狀態碼和回應，再移植到 Rattle，用同一批請求加上一份移植者沒看過的錄製驗收；先定義哪些不穩定欄位可忽略，並保留刻意寫錯時會失敗的案例。HTTP 層、物件／字典或 I/O 的缺口要在這個試點驗證，不把它們算成已支援。這不是做新語言或框架的證據。

## 目標

做出 [Rust Anything](https://github.com/erkamyaman/rust-anything) 的 [Rattle](https://github.com/anthropics/rattle) 版：把現有程式（C、Python、TypeScript 等）移植到 Rattle，並且只有在「Rattle 的證明通過」加上「原程式錄下來的每一筆行為都重放一致」時才放行。

`rattle-anything` 是暫定的名字。本專案採用 [MIT 授權](LICENSE)。

## 設計的三個決定

1. **錄製不重寫。** 直接用 Rust Anything 的 `bridge` 和 `record`，只讀它寫出的 `rust-anything.json`、`cases.jsonl`、`recorded-from.json`。沒有複製它的程式碼，也沒有 fork。
2. **移植不嵌回原程式。** Rattle 的文件寫明，被外部程式呼叫的 Rattle 程式必須設 `proved = False`。所以移植是一個 `rattle_library`，旁邊產生一個 `rattle_binary` 從標準輸入讀案例、把答案印出來，比對在外面做。整支程式沒有外部程式碼，可以拿到完整的證明。
3. **過關分級。** 第一級是「Rattle 證明安全，而且每筆錄製都一致」，`gate` 指令做的就是這一級。第二級（不 panic、會結束）和第三級（符合 AnTT 寫的規格）還沒做。

## 2026-12-19 暫停時：跑過的和沒跑過的

| 項目 | 狀態 | 怎麼知道的 |
|---|---|---|
| 工具本身（Rust，27 個測試） | 跑過 | `cargo test` |
| 用 Rust Anything 6.3.0 錄 C、Python、TypeScript，不編 Rust | 跑過 | 見各範例的 `recording/` |
| C 範例 1026 筆、Python 568 筆、TypeScript 446 筆 | 跑過，全對 | **用 rustc 代打編譯**，不是 Rattle |
| 整支 CLI 的路徑（Rust Anything 的 `app replay --build`） | 跑過，54 筆全對 | 同上，rustc 編的 |
| 各種取巧被 `check` 擋下 | 跑過 | 測試和手動放的錯 |
| 產生的 `MODULE.bazel`、`BUILD.bazel` 接得上 Rattle 的規則 | 跑過 | Bazel 9.3.1 的 `bazel build --nobuild`，四個範例都分析通過，寫錯標籤或屬性會失敗 |
| `gate` 指令的流程 | 只用替身跑過 | 測試裡用一支假的 Bazel |
| Rattle 接受產生的 `.rs`／`.rt` 檔 | **沒跑過** | 只對照過 Rattle 的方言文件和函式庫原始碼 |
| 任何 Rattle 的證明 | **沒跑過** | 需要 bootstrap 出來的編譯器 |
| 用 AnTT 單獨編移植（Rattle 的 stage 0 路徑） | 跑到一半就停了，沒有結論 | 見下面「AnTT 單獨編譯的實驗」 |

「rustc 代打」的意思：移植和重放程式都是只用標準庫的普通 Rust，照 Rattle 的文件，它的 Rust 方言吃同一份 `.rs`。所以沒有 Rattle 的機器先用 rustc 編來重放。這只是排練，什麼都沒證明。

## 2026-12-19 原計畫（前兩項已完成，保留作為重驗參考）

### 1. 編出 Rattle 的編譯器

需要 x86-64 Linux、AVX2、32 GiB 記憶體，Rattle 的 README 寫 12 核要 4 到 6 小時。

```sh
bash scripts/build-rattle.sh        # 先檢查機器，再 clone 到 ~/rattle 並跑 ./bootstrap.sh
```

在 WSL 上要注意三件事：WSL 預設只拿 Windows 一半的記憶體，要在 `.wslconfig` 的 `[wsl2]` 設 `memory=48GB` 之類再 `wsl --shutdown`；checkout 要放在 WSL 自己的檔案系統，不要放 `/mnt/c` 或 `/mnt/d`；終端機關掉背景工作就會停，所以腳本是前景執行。

腳本的檢查部分試過。bootstrap 本身沒人跑過。

### 2. 第一次真的 Rattle 建置

```sh
bash scripts/first-rattle-build.sh   # 預設用 ~/rattle，對 examples/c-checksum 跑 gate，記錄寫到 first-build.log
```

這一步最可能出狀況，因為是第一次讓 Rattle 讀產生的檔案。預期會看到的問題類型和處理方式：

- **Rattle 不接受某個寫法。** 改 `src/codegen.rs` 裡的樣板（重放程式）或範例的 `port/src/port.rs`，跑 `rattle-anything refresh <單元>`，再用 `--stand-in` 確認 rustc 那邊沒壞，然後重跑 gate。
- **`gate` 預設不讀 Bazel 的 rc 檔**（`--ignore_all_rc_files`，為了擋掉用 rc 檔換編譯器的取巧）。如果機器靠 rc 檔設定代理或快取，加 `--rc-files`，紀錄會註明。
- **記憶體不夠。** `gate --jobs 2`。
- Rattle 的文件提醒，建置失敗後 `bazel-bin` 會留著上一次成功的執行檔。`gate` 只認 Bazel 的結束代碼，手動操作時也要這樣。

通過之後，把 README 的狀態表更新，並對 `examples/py-words` 和 `examples/ts-text` 也跑 gate。

### 3. 合約和證明

從 `adler32` 開始，Rattle 自己有一份已證明的版本可以對照：`rattle/examples/zlib/format/src/adler32.rt` 和它的 `proofs/`。做法是把函式搬到 `.rt` 檔加上 `#![dialect(Rust)]`，先加 `#[never_panics]` 或 `#[total]`，再加對照 `specs/` 的 `ensures`。`.rs` 檔裡不能寫合約。

要一起做的：`gate` 加上第二、三級；有合約之後 rustc 代打就不能用了（`replay --stand-in` 會拒絕）。一個還沒做的點子是用 `antt nf` 在錄製的輸入上計算規格的值，確認規格本身和原程式一致。

### 4. 型別

物件、字典、類別、回呼還不能過線，用到的函式會被 `init` 列為沒移植。這是讓真實專案能用的最大缺口。

## AnTT 單獨編譯的實驗

Rattle 的 bootstrap 第 0 階段只編 AnTT（Cargo，我這台 4 核花了約 24 分鐘）。`rattle/reference/stage0/stage0.sh --unproved` 可以只靠 AnTT 把 Rattle 原始碼編成執行檔，用的是「參考前端」加上已證明的 bootstrap 後端，不經過完整的編譯器。這條路的限制，照 Rattle 自己的文件：

- 只讀 `.rt` 檔，所以 `.rs` 要改名並加 `#![dialect(Rust)]`。
- `main` 要回傳 `u8` 或 `ExitCode`。產生的重放程式因此改成回傳 `std::process::ExitCode`，rustc 和 Rattle 都吃。
- 解析 `std` 的名字要 17 GB 記憶體。
- 方言裡的溢位不會 panic，浮點比較這類需要「寬鬆」特徵的程式會被拒絕。
- 不檢查借用和合約。它是另一個前端，「盡力而為」，不是語言的定義。

所以它不能取代真的建置，但可以在沒有編譯器時先看 Rattle 那邊的前端吃不吃移植的程式。

我對 `examples/c-checksum` 的移植試了這條路：只用 `core`，把 1026 筆錄製寫成不做 IO 的呼叫（`experiments/antt-stage0/embed.py`），回傳不符的筆數。腳本是 `experiments/antt-stage0/run.sh`。

**結果：停在半路，沒有結論。** 後端的證明、語法、`core`、移植和檢查程式這三個 crate 的名稱解析都過了，沒有回報失敗。接著的 MIR 轉換做了 572 批裡的 57 批（3 個工作同時跑，約一分鐘），使用者要求暫停時我把它停了，沒有產生執行檔。所以還不知道型別和轉換階段會不會拒絕什麼，也不知道編出來的程式答案對不對。照那個速度，從頭重跑大約十幾分鐘，其中後端的證明和 `core` 佔八分鐘左右。

## 檔案在哪裡

```
src/            工具：main（指令）、unit（清單和型別對應）、types（線上的值）、codegen（產生的檔案）、
                replay（重放和比對）、check（靜態檢查）、gate（關卡）、standin（rustc 代打）
tests/          端到端測試，會呼叫 rustc
examples/       c-checksum、py-words、ts-text 三個單元，c-checksum-cli 是整支程式
scripts/        build-rattle.sh、first-rattle-build.sh
skills/         給 agent 的 SKILL.md
experiments/    AnTT 單獨編譯的實驗用到的腳本
```

## 接手前先確認現況

```sh
cargo test                                                   # 27 個
cargo build --release
./target/release/rattle-anything check examples/c-checksum   # 六項都 pass
./target/release/rattle-anything replay examples/c-checksum --stand-in   # 1026/1026
```

要重錄的話需要 `cargo install rust-anything --locked --version 6.3.0`，以及原程式的執行環境（cc、python3、node）。

## 讀文件和原始碼得來、容易踩到的事

Rattle：

- 根檔是 `.rs`，或根檔有 `#![dialect(Rust)]` 而 `main` 沒有子句時，整個 crate 可以做 IO。所以移植的根必須是純 Rattle 的 `lib.rt`，`check` 會擋。
- 建置規則裡除了 `proved`，還有 `proves_on_build`、`unproved`、`axioms`、`logic` 等會削弱證明的屬性，所以 `check` 對 `BUILD.bazel` 用白名單。
- `String` 不是 `Deref`，但透過 `DerefStr` 找得到 `str` 的方法。沒有型別的數字字面值可能被推成和 rustc 不同的型別，所以產生的程式和範例都把型別寫明。
- 函式庫沒有 `wrapping_rem`，沒有 JSON，沒有套件管理。
- 從別的 Bazel 模組用 Rattle 的方式在 `rattle/tests/outside`，`MODULE.bazel` 的寫法是照它來的。

Rust Anything：

- C 的驅動程式會把整數引數轉成參數的 C 型別，所以錄製裡會有超出 `int` 的值，重放時要照 C 的轉型取低位元。
- `recorded-from.json` 的 `cases_hash` 是前 `cases` 行（每行加換行）的 FNV-1a 64。工具在 `init` 和每次重放都會核對。
- 錯誤錄成字串，Python 和 JS 是「類別: 訊息」，比對類別。Go、C、Swift 比對全文。
- JavaScript 的字串可能有半個代理對，錄成 `{"$utf16": [...]}`。要用 `init --utf16 函式名`。
- 產生的輸入不一定分得出兩種寫法。Python 的 `sum` 有誤差補償，201 筆產生的輸入分不出它和單純累加，要自己用 `record --inputs` 補。

## 環境備註

寫這份的雲端機器擋掉了 `releases.bazel.build` 和 `bcr.bazel.build`。當時的替代做法，只有在同樣受限的網路才需要：

```sh
export BAZELISK_BASE_URL=https://github.com/bazelbuild/bazel/releases/download
git clone --depth 1 https://github.com/bazelbuild/bazel-central-registry ~/bcr
bazel build --registry=file://$HOME/bcr --nobuild //replay:checksum_replay
```

## 同名的專案

2026-12-19 在 GitHub 上搜尋得到的：`fatihuzuntas/rattle-anything` 是公開的 Rust 專案，同一天建立，簡介寫的是把程式移植到 Rattle、和原程式比對、再證明合約。另外還有幾個同名但幾乎是空的 repo。使用者要求參考它的範圍切法、不要做重複的事。我還沒讀它的內容，所以兩邊重疊多少、這個 repo 該往哪邊切，都還沒有結論，這是接手後要先做的事之一，方向由使用者決定。

## 使用者定下的事

- 不要從 Claude 這邊開 Claude Code session。
- Rattle 的工具鏈由使用者或他自己的 agent 在他的機器上編。
- 原交接時 repo 為私有。名字仍為暫定。
