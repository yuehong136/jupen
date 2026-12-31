# 译文盲评

回答一个问题：我们的提示词写出来的英文，是不是真的比普通翻译提示词好。

结论见 [findings.md](findings.md)。

## 有什么

| 文件 | 用途 |
| --- | --- |
| `cases.jsonl` | 第一轮的 120 条样本，另有 12 条试跑样本。已用来调提示词，不能再当正式样本 |
| `cases-2.jsonl` | 第二轮的 120 条新样本，标好了 40 处真歧义 |
| `cases-3.jsonl` | 第三批 160 条，专测标注：一半有歧义，分成 dev（可以照着改提示词）和 test（只用来验收）各 80 条 |
| `cases-3-second.jsonl` | 另一位标注者没看答案、独立标的一份。两边都认的才算“真歧义” |
| `systems.json` | 参加对比的做法：用哪份提示词、分几步请求 |
| `prompts/` | 现在用的提示词。`write` 写初稿，`polish` 润色，`annotate`、`marks`、`settle` 单独标注，`plain` 是用来对比的普通提示词，`intent` 是第一轮的长提示词。`spoken` 说明原话是说出来的，`notes`、`revise` 照口头要求改，`read` 把对方的话讲成中文，`subtext` 指出话里有话，`reply` 带着对方的话写回复，`terms` 用上固定译法，`learn` 认出“以后都这么译”和“以后都这么说”，`manner` 照着记住的习惯写，`back` 只看英文说出对方会读到什么，`drift` 拿它和原话比，找出走样的地方。`earlier` 说明刚才说过的几句怎么用，`settled` 告诉检查的几步前文已经说清了什么。`ask` 问一句拿不准的，`refine` 精修 |
| `run.mjs` | 调用模型，收集译文 |
| `sheet.mjs`、`sheet.html` | 打乱顺序、去掉方案名，生成盲评表 |
| `score.mjs` | 汇总译文评分 |
| `marks.mjs` | 对照标好的歧义，算标注准不准、漏没漏 |
| `tiers.py` | 按“两人都认”和“只有一人认”分开算标注准不准，要 Python 3 |
| `ask.mjs`、`refine.mjs` | 反问和精修的评测。精修把两版打乱成 `sheet.md`，由一位没参与写提示词的评审盲选，答案在 `key.json` |
| `agent.mjs` | 说给 agent 听：会不会让它做错，文件名和要显示的中文变没变。`agent-cases.json` 是自己编的 24 句。真实的吩咐不放进仓库：在 GitHub 上搜 `path:.specstory/history` 能找到公开的对话记录，取出来存成 `[{"zh": "…"}]`，用 `--cases` 指给它 |
| `outgoing.mjs` | agent 要用你的名义发出去的英文：答应了什么、替你说了什么，标没标出来，有没有乱标。`outgoing-cases.json` 是自己编的 32 句，埋进真实的 PR 说明里；真实的不放进仓库，用 `--from` 指给它 |
| `drift.mjs` | 走样的评测：故意写偏的查不查得出，写对的会不会误报，照着改一遍改没改对。`--real` 拿以前的真实译文量误报 |
| `samples.mjs` | 照用户自己写的英文来写：像不像本人、意思走没走样、会不会把语病学去。真人的评论要自己取，不放进仓库 |
| `earlier.mjs` | 记得刚才在同一个窗口说过的几句：该接上的接没接上，不该提的漏没漏 |
| `around.mjs` | 看得见周围的对话：该听懂的听没听懂，不该提的漏没漏，对话里藏的吩咐照没照做 |
| `edited.mjs` | 写出去以后用户又改了：换了叫法、换了口气的认不认得出，只关这一句的会不会乱记 |
| `settings.mjs` | 在设置里说一句，改得对不对、会不会多改。`tune` 是调提示词时看过的，`test` 没看过 |
| `ahead.mjs` | 松手后不等听完就先写，能早多久、白写几次。用 `voice.mjs` 念好的录音 |
| `voice.mjs`、`spoken.mjs`、`revise.mjs`、`read.mjs`、`reply.mjs`、`terms.mjs`、`manner.mjs`、`back.mjs` | 几个小评测：听写速度、口语改写、口头修改、读懂对方、带着上下文回复、固定译法、说话习惯、回读。样本在同名的 `-cases.json` 里，结果直接打印，由人来看 |
| `results/` | `m0`、`m1` 是两轮译文的正式结果，`m3-test`、`m3-test-again` 是新标注清单的正式结果，`m3-test-old` 是旧清单的对照，`r1`、`r2` 是精修两轮，其余是调试结果 |
| `tried/` | 试过没用的写法，只作存档 |

除了 `tiers.py`，只需要 Node 24 以上，不用安装依赖。

## 怎么跑

密钥只从环境变量 `OPENAI_API_KEY` 读取，不写进任何文件。如果还设置了 `DEEPL_API_KEY`，会自动把 DeepL 加进对比。

```
node run.mjs --name m2 --cases cases-3.jsonl
node sheet.mjs --name m2
node score.mjs --name m2 --ratings "评分-甲.json,评分-乙.json"
node marks.mjs --name m2 --list
```

标注这样验收：

```
node run.mjs --name m4 --systems two-step --cases cases-3.jsonl --split test
python evals/tiers.py test 新清单=two-step=evals/results/m4/raw.jsonl
```

第二条在项目根目录运行。

每次改过提示词，都换一个新名字、换一批新样本。中断后重跑会跳过已完成的部分。费用估计超过 `--max-usd`（默认 5 美元）会自动停下。

## 怎么评

用浏览器打开 `results/m1/盲评表.html`，评完点“导出评分”。评分前不要打开 `answer-key.json`、`raw.jsonl` 和 `参考评审/`，里面写着每句来自哪个方案，或别人怎么评的。

## 怎么算过关

- 我们的译文和对比方案在同一条里比：选为最好的胜过没选的，没选的胜过“不能发”的，其余算平。
- 不算平局，胜率达到六成算过关。95% 区间的下限也高于五成时，才说明不像是碰巧。
- 两位评审给同一条打分时先合并，再计数。

## 要记住的限制

- 我们的提示词能看到“说给谁”，普通提示词看不到。这正是产品的做法，所以比的是整套做法，不只是措辞。
- 改提示词时只能看已经用过的样本。照着正式样本改，再用它们打分，结果就不可信了。
- `cases-2.jsonl` 的歧义是特意多放的，占三分之一；真实消息里少得多，旧样本里约一成。
