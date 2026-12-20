# 整支命令列程式的移植

`original/` 是一支小的 C 程式：每個引數印一行 Adler-32、FNV-1a 和字數。`port/src/main.rs` 是它的移植，一個檔案，只用標準庫。

這條路不需要 rattle-anything。Rust Anything 的 `app record` 和 `app replay` 只從外面執行程式，所以任何執行檔都能拿來重放，Rattle 編出來的也一樣。

2026-12-19 實際跑過的步驟，用的是 Rust Anything 6.3.0，移植用 rustc 代打編譯：

```sh
cd examples/c-checksum-cli
cc -O2 -o checksum original/main.c original/checksum.c original/text.c
rust-anything app record . --inputs inputs.jsonl -- ./checksum      # 錄下原程式的行為
rust-anything app replay .                                           # 原程式自己要先全過
rustc --edition 2024 -C overflow-checks=on -C panic=abort -o checksum-port port/src/main.rs
rust-anything app replay . --build ./checksum-port                   # 移植
```

把移植裡的字數加法改錯之後，同一個指令回報不符並以 1 結束。

有 Rattle 工具鏈之後，把 `MODULE.bazel` 裡的路徑改成 Rattle 的位置，跑 `bazel build //port:checksum`，再把 `--build` 換成 `bazel-bin/port/checksum` 就是正式的重放。這兩個建置檔通過了 Bazel 的分析（`bazel build --nobuild //port:checksum`），還沒用 Rattle 編過。
