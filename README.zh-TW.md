# rattle-anything

[English](README.md) | [繁體中文](README.zh-TW.md)

把現有程式移植到 [Rattle](https://github.com/anthropics/rattle)，並用原程式錄下來的行為檢查移植結果。名字是暫定的。

錄製交給 [Rust Anything](https://github.com/erkamyaman/rust-anything) 原樣去做。這支工具接手後半段：把錄製轉成 Rattle 讀得懂的案例、產生一個獨立的重放執行檔、在外面比對答案、擋掉常見的取巧方式，最後用一個 `gate` 指令把「檢查、開著證明的 Rattle 建置、重放」串成一關。

## 現在做到哪裡

版本 0.2.1；2026-12-20 新增[真 Rattle 實測紀錄](docs/scope-and-first-gate.zh-TW.md)。交接見 [HANDOFF.md](HANDOFF.zh-TW.md)。

| 項目 | 狀態 |
|---|---|
| 用 Rust Anything 6.3.0 錄製 C、Python、TypeScript 範例，不編任何 Rust | 跑過 |
| `init`、`replay`、`check`、`toolchain`、`refresh` 五個指令 | 跑過，27 個測試通過 |
| C 範例五個函式，用 rustc 代打重放 | 跑過，1026 筆全對 |
| Python 範例三個函式（陣列、具名引數、會拋錯），用 rustc 代打重放 | 跑過，568 筆全對，事後再錄的 1362 筆也全對 |
| TypeScript 範例兩個函式，其中一個的文字用 UTF-16 傳，用 rustc 代打重放 | 跑過，446 筆全對 |
| 整支命令列程式，用 Rust Anything 自己的 `app replay` | 跑過，54 筆全對 |
| 故意放錯的移植和各種取巧 | 跑過，全部被擋下，例外寫在「check 擋什麼」最後一段 |
| 產生的 `MODULE.bazel` 和 `BUILD.bazel` 接得上 Rattle 的規則 | 跑過：Bazel 9.3.1 的 `bazel build --nobuild`，四個範例都分析通過，寫錯標籤或屬性會失敗 |
| 用真 Rattle 跑 `gate`：C、Python、TypeScript | **2,040 / 2,040**；安全性建置與回放皆通過。Python 原有 689 筆未移植案例未執行 |
| 合約和證明這一級的關卡 | 還沒做 |

「rustc 代打」只是排練。移植檔和重放程式都是只用標準庫的普通 Rust，Rattle 的 Rust 方言照文件說也吃同一份 `.rs` 檔，所以沒有 Rattle 的機器可以先用 rustc 編來跑重放。rustc 什麼都不證明，這樣跑出來的結果不算過關。

產生的程式和四個範例的移植，我對照過 Rattle 的方言文件和函式庫原始碼，用到的每個方法在 Rattle 的函式庫裡都找得到。這是讀文件得來的判斷，不是編譯結果。C、Python、TypeScript 的函式範例後來已用真 Rattle 建置並回放；整支 CLI 尚未做同樣驗收。

## 為什麼用獨立執行檔

Rust Anything 把 Rust 移植嵌回原程式裡呼叫。Rattle 的文件說，被外部程式呼叫的 Rattle 程式必須關掉證明（`proved = False`），那樣就失去用 Rattle 的意義。所以這裡反過來：移植是一個 Rattle 函式庫，旁邊產生一個 Rattle 執行檔，從標準輸入讀案例、呼叫移植、把答案印到標準輸出，比對在外面做。整支程式沒有外部程式碼，Rattle 可以給它完整的證明。

移植的根檔 `port/src/lib.rt` 是純 Rattle，沒有 IO 的宣告，所以底下的移植不能印東西、不能讀檔，也就讀不到錄製。重放程式可以做 IO，所以它必須是工具產生的那一份，一個字都不能改。

## 用法

需要 Rust 工具鏈（編這支工具和代打用）和 Rust Anything（錄製用）。

```sh
cargo build --release          # 產生 target/release/rattle-anything
cargo test                     # 27 個測試，其中 5 個會用 rustc 走完全程
```

以一個 Python 檔為例：

```sh
# 1. 錄製：Rust Anything 原樣使用，只要它的 rust-anything.json 和 cases.jsonl
rust-anything bridge <repo> src/textkit/words.py
rust-anything record <repo>/rust/words-rs
rust-anything record <repo>/rust/words-rs --inputs extra.jsonl    # 補上產生器沒碰到的情況

# 2. 產生單元資料夾：移植的骨架、重放程式、Bazel 檔。預設寫到 <repo>/rattle/words
rattle-anything init <repo>/rust/words-rs
rattle-anything init <repo>/rust/words-rs --keep "slugify: 需要 Unicode 正規化表"   # 明講某個函式留在原程式
rattle-anything init <repo>/rust/text-rs --utf16 initials     # JavaScript：這個函式的文字用 UTF-16 傳，見下面

# 3. 把 port/src/port.rs 裡每個 panic! 換成移植，然後排練
rattle-anything replay <repo>/rattle/words --stand-in

# 4. 不需要工具鏈的檢查
rattle-anything check <repo>/rattle/words
```

有 Rattle 的原始碼、還沒有編譯器的時候，可以先確認建置檔接得上 Rattle 的規則。這一步不會編譯，也不證明任何東西：

```sh
rattle-anything toolchain <repo>/rattle/words --rattle <rattle checkout>/rattle
cd <repo>/rattle/words && bazel build --nobuild //replay:words_replay
```

有 Rattle 工具鏈之後：

```sh
rattle-anything toolchain <repo>/rattle/words --rattle <rattle checkout>/rattle
rattle-anything gate <repo>/rattle/words
```

`gate` 依序做三件事，三件都過才算過：

1. `check` 的全部檢查。有一項沒過就不建置。
2. 在單元資料夾裡跑 `bazel --ignore_all_rc_files build //replay:<名字>_replay`。Rattle 的建置只有在證明全部通過時才成功。Rattle 的文件提醒，建置失敗後 `bazel-bin` 裡會留著上一次成功的執行檔，所以這裡只認 Bazel 的結束代碼。
3. 用這次建置出來的執行檔重放全部案例。

過關之後它寫一份 `.rattle-anything/gate.json`，記下編譯器的雜湊、Rattle checkout 的 commit、錄製的雜湊、每個函式的筆數，以及哪些函式沒移植。記憶體不夠時可以加 `--jobs 2`。

過這一關的意思是第一級：Rattle 證明了移植是安全的，而且移植在每一筆錄製上的答案都和原程式一樣。它不表示移植不會 panic、一定會結束，或符合某個合約。那是之後的級別，要在移植裡寫合約和證明。

其他指令：

- `rattle-anything refresh <單元>`：工具更新之後，照單元自己的清單把重放程式重寫一次。
- `replay` 和 `gate` 都能加 `--also <另一份 cases.jsonl>`，同一個單元的另一份錄製也要全對。見下面「事後另錄一份」。

結束代碼：0 是全部通過，1 是有案例不符或檢查沒過，2 是工具本身出錯（例如錄製被改過、還沒指定 Rattle 的位置）。

## 單元資料夾

```
rattle-anything.json     這支工具的清單：匯出的函式、型別、錄製的 sha256、沒移植的函式和原因
recording/               cases.jsonl 和 Rust Anything 的兩個清單，原樣複製
original/                原程式的複本，給寫移植的人看，也給 literals 檢查用
port/                    移植：一個 rattle_library
  src/lib.rt             純 Rattle 的根，不含 IO 宣告，所以底下的移植不能做 IO
  src/port.rs            移植本身，Rust 方言，只寫一次，之後歸作者
  BUILD.bazel
replay/                  重放程式：一個 rattle_binary，由工具產生，不能改
  src/main.rs
  BUILD.bazel
MODULE.bazel             指向 Rattle 的 checkout，只能寫這一件事
```

## 案例怎麼傳

Rattle 的函式庫裡沒有 JSON 解析器，所以工具先把每筆案例轉成一行文字，重放程式只需要很小的解碼：

```
送出：  行號 <tab> 函式名 <tab> 引數 ..
回來：  行號 <tab> ok <tab> 值
        行號 <tab> err <tab> 錯誤訊息的位元組（十六進位）
        行號 <tab> bad                （重放程式讀不懂這筆）
```

整數用十進位，浮點數用位元樣式的十六進位（不經過十進位轉換，所以不會有捨入差異），文字和位元組用十六進位，可省略的值用 `~` 代表沒有、`=` 接在值前面代表有，陣列寫成 `個數[項目,項目]`，可以巢狀。

Rattle 的 panic 會直接終止行程，沒有辦法攔。重放程式一死，工具把它正在處理的那一筆記成當掉，再開新行程接後面的案例。跑太久的那一筆記成逾時。

目前能過線的型別：`bool`、8 到 64 位元的整數、`f32`、`f64`、文字、位元組、它們的可省略版本，以及它們的陣列。Python 用名字傳的引數會對回參數的位置。物件、字典、類別、回呼還不行：`init` 會把用到這些型別的函式列為沒移植並說明原因，它們的案例不重放，每次報告都會列出筆數。屬於已移植函式、卻送不出去的案例一律算失敗，不會默默跳過。

JavaScript 的字串是一串 UTF-16 單位，`text[0]` 這類寫法會把表情符號切成半個，那樣的字串 Rattle 的 `&str` 裝不下。Rust Anything 產生的輸入刻意包含這種情況：TypeScript 範例的 446 筆裡有 23 筆。預設把文字當 `&str` 傳，這些案例送不出去，算失敗，訊息會提示改用 `init --utf16 函式名`。加了之後那個函式的文字改用 `&[u16]` 進、`Vec<u16>` 出，移植就能照 JavaScript 的方式一個單位一個單位處理。

比對規則跟著 Rust Anything：NaN 對 NaN 算相同，`-0.0` 和 `0.0` 不同；拋出的錯誤比對類別（訊息冒號前的部分），Go、C、Swift 沒有類別就比對全文；C 的整數引數超出參數型別時照 C 的轉型取低位元。Rust Anything 的浮點容差和忽略鍵順序這兩個設定這裡不採用，浮點數一律逐位元比對，只會比它嚴。

## check 擋什麼

移植可以不做事就讓每筆案例都對，也可以不證明就讓建置通過。`check` 讀單元的檔案找這兩類取巧：

- **recording：** `cases.jsonl` 必須是 `init` 當時釘住的那份，也必須符合 Rust Anything 錄製時記下的行數和雜湊。
- **build files：** 兩個 `BUILD.bazel` 用白名單：只能設 `name`、`deps`，以及只是給建置更多資源的 `threads`、`large`、`proof_megabytes`、`stack_size`、`table_space`、`const_eval`。其他屬性一律拒絕，包括 `proved`、`proves_on_build`、`unproved`、`axioms`、`logic`、`cc_deps`、`rust_deps`。只能依賴 Rattle 自己的函式庫。`MODULE.bazel` 只能指向 Rattle。單元裡不能有 `.bazelrc`、別的建置檔或 `tools/bazel`，`.bazelversion` 只能是單純的版本號。
- **replay：** `replay/src/main.rs` 必須和工具產生的一字不差，旁邊不能有別的檔案。
- **port：** 移植的原始碼不能有 `unsafe`、`extern`、`asm fn`、`#[unconfined]`、`include!` 一類的巨集或 `#[path]`。根檔必須是 `lib.rt`，不能改成 `.rs` 或設成 Rust 方言，否則整個移植就能做 IO。
- **unported：** 不能留著沒移植的骨架。
- **literals：** 移植裡寫死的字串（8 個字元以上）和數字（5 位有效數字以上）如果等於錄製裡的引數或結果，而原程式沒有寫出這個值，一兩個只點名，三個以上算失敗。錯誤訊息不算，因為移植本來就要寫出它回傳的錯誤類別。

這些是文字掃描，抓得到直接的寫法，抓不到所有花招。我試過一個漏網的例子：只背幾組邊界值（像 64 位元整數的最大值）的小表格會過，因為這些數字在正當的移植裡也常出現。

### 事後另錄一份

真正擋得住「只背錄製」的做法，是用移植的人沒看過的輸入再驗一次。審查的人可以自己再錄一份，產生更多案例或加自己的輸入，然後一起重放：

```sh
rust-anything record rust/words-rs --count 600            # 在 repo 的另一份複本裡
rattle-anything gate rattle/words --also /別處/cases.jsonl
```

Python 範例我這樣做過：把每個函式的產生筆數從 200 拉到 600 再錄一次，三個函式 1362 筆全對。測試裡也有反例：只認得錄製裡那幾個輸入的移植，錄製全過，另錄的那份就不過。

## 錄製本身也會有盲點

移植 Python 範例的 `mean` 時遇到一個實例。CPython 3.12 之後的 `sum` 對浮點數會做誤差補償，結果和單純累加不一定相同。我故意寫了一個單純累加的版本，Rust Anything 產生的 201 筆輸入全部通過，因為這些輸入剛好分不出兩種寫法。用 `record --inputs` 補了四筆輸入，其中兩筆會讓兩種寫法的答案不同，單純累加的版本才被抓到。

所以「重放全過」只代表在錄到的輸入上一致。知道原程式有哪個容易錯的規則，就要為它補輸入。

## 四個範例

- `examples/c-checksum`：C 的五個函式（Adler-32、FNV-1a、clamp、gcd、mean3）。1026 筆。
- `examples/py-words`：Python 的 `chunk`、`page_count`、`mean`。`slugify` 用 `--keep` 留在原程式（需要 Unicode 正規化表），`word_counts` 和 `clipped` 因為型別過不了線而自動略過。568 筆重放，另外 689 筆屬於沒移植的三個函式。
- `examples/ts-text`：TypeScript 的 `shout` 和 `initials`。`initials` 取每個字的第一個 UTF-16 單位，所以用 `--utf16`。446 筆。
- `examples/c-checksum-cli`：整支命令列程式的移植。這條路不需要 rattle-anything，用 Rust Anything 的 `app record` 和 `app replay --build` 從外面重放任何執行檔。資料夾裡的說明有實際跑過的指令。要用 Rattle 編的時候，把它的 `MODULE.bazel` 裡的路徑改成 Rattle 的位置。

## 編 Rattle 和第一次建置

`scripts/` 裡有兩支腳本，給有 x86-64 Linux 機器的人用：

- `bash scripts/build-rattle.sh`：先檢查機器（x86-64、AVX2、記憶體、需要的工具、是不是放在 WSL 的 Windows 磁碟上），再把 Rattle 抓到 `~/rattle` 並跑它的 bootstrap。Rattle 的 README 寫 12 核、32 GiB 記憶體要 4 到 6 小時。2026-12-20 在 16 GiB x86-64 Linux 雲端完成 Rattle 自舉；這不是通用的硬體門檻。
- `bash scripts/first-rattle-build.sh`：工具鏈好了之後，對 `examples/c-checksum` 跑一次 `gate`，把過程記到一個 log 檔。用假的 checkout 和假的 Bazel 走過一遍，確認腳本自己的步驟沒問題。真 Rattle 的 C 關卡已通過；重跑若失敗，要保存這一次的 log，不能用舊收據當作通過。

`skills/rattle-anything/SKILL.md` 是給 agent 的使用說明：流程、移植的規則、不能做的事、怎麼讀不符的案例、要回報什麼。

## 接下來

[同名專案比較、真 Rattle 實測與重驗方式](docs/scope-and-first-gate.zh-TW.md)

下一步先挑一個小型 HTTP 服務，驗證能否用原服務錄下的請求／回應，驗收 AI 產生的 Rattle 移植。物件、字典與業務合約仍未支援或驗證；由試點暴露的缺口決定優先順序。

## 來源和授權

`examples/` 裡的原程式來自 Rust Anything 的測試範例（MIT 授權，授權全文放在各範例的 `original/` 資料夾）。這支工具沒有複製 Rust Anything 的程式碼，只呼叫它的 CLI、讀它寫出的檔案。本專案採用 [MIT 授權](LICENSE)。
