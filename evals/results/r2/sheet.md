## 0（客户）
王总您好，上次报价之后原材料涨了不少，我们内部算了几遍，确实撑不住原来的价格了。想跟您商量从下个月起单价上调6%，已经下的单不受影响。您看哪天方便，我过去当面聊。

**A** Hello Mr. Wang,

Raw material costs have gone up considerably since our last quote. We’ve run the numbers several times, and we can no longer maintain the current price.

We’d like to discuss a 6% increase in the unit price starting next month. Any orders you’ve already placed will not be affected.

When would be a good day for me to stop by and discuss this in person?

## 1（客户）
非常抱歉，昨晚的发布导致你们后台有四十分钟打不开。原因是我们漏测了一个旧版本的兼容。现在已经恢复，数据没有丢。我们今天会把完整的事故说明发给您，这个月的服务费也会相应减免。

**A** We’re very sorry that last night’s release made your admin portal inaccessible for 40 minutes. This happened because we missed a compatibility test for an older version. Access has now been restored, and no data was lost.

We’ll send you a full incident report today and reduce this month’s service fee accordingly.

**B** We’re very sorry that last night’s release made your admin portal inaccessible for 40 minutes. We hadn’t tested compatibility with an older version. Access has now been restored, and no data was lost.

We’ll send you a full incident report today and reduce this month’s service fee accordingly.

**C** We’re very sorry that last night’s release made your admin portal inaccessible for 40 minutes. This happened because we overlooked compatibility testing for an older version. Access has now been restored, and no data was lost.

We’ll send you a full incident report today and reduce this month’s service fee accordingly.

## 2（同事）
这个方案我看了，方向没问题，但是工期我觉得太乐观了，光联调就得两周。要不先砍掉报表那块，把主流程按时上了，报表放二期。你要是同意我今天就去跟产品说。

**A** I’ve looked over the plan, and the overall direction looks good, but I think the timeline is too optimistic. Integration testing alone will take two weeks. What if we move reporting to phase two so we can launch the core workflow on time? If you’re on board, I’ll talk to the product team today.

## 3（同事）
想跟你说个事，你别多想。最近几次评审你都是会前才发文档，大家没时间看，讨论就很散。下次能不能提前一天发出来？你的方案本身是好的，别因为这个吃亏。

**A** I wanted to flag something, and I hope you won’t take it the wrong way. For the last few reviews, you’ve sent the docs out right before the meeting, so people haven’t had time to read them and the discussion has been all over the place. Could you send them out a day in advance next time? Your proposal is solid, and I’d hate for the timing to work against you.

**B** I wanted to flag something, and I hope you won’t take it the wrong way. For the last few reviews, you’ve sent the docs out right before the meeting, so people haven’t had time to read them and the discussion has been a bit all over the place. Could you send them out a day in advance next time? Your proposal is solid, and I’d hate for the timing to work against you.

## 4（客户）
感谢您的信任，不过这个项目我们可能接不了。你们要的上线时间是三月底，我们手上的人要到四月中才空得出来，硬接只会耽误您。如果时间能往后挪，我们非常愿意做；挪不了的话，我可以介绍一家靠谱的给您。

**A** Thank you for trusting us with this project. I’m afraid we may not be able to take it on. You’re looking to launch at the end of March, but our team won’t be available until mid-April. If we took it on anyway, we’d only end up holding things up for you.

If there’s room to move the launch date back, we’d be very happy to work with you. If the deadline is firm, I can put you in touch with another reliable firm.

**B** Thank you for trusting us with this project. I’m afraid we may not be able to take it on. You’re looking to launch by the end of March, but our team won’t be available until mid-April. If we took it on anyway, we’d only end up delaying your launch.

If there’s room to move the launch date back, we’d be happy to work with you. If the deadline is firm, I can put you in touch with another team I trust.

**C** Thank you for trusting us with this project. I’m afraid we may not be able to take it on. You’re looking to launch by the end of March, but our team won’t be available until mid-April. If we took it on anyway, we’d only end up delaying your launch.

If there’s room to move the launch date back, we’d be very happy to work with you. If the deadline is firm, I can put you in touch with another team I trust.

## 5（开源社区）
感谢你的 PR！思路我是认可的，不过这样改会让所有调用方都多一次内存分配，热路径上不太能接受。能不能改成只在开启选项的时候才走新逻辑？另外麻烦补一个测试，覆盖一下空输入的情况。

**A** Thanks for the PR! I agree with the approach, but this change adds an extra memory allocation for every caller, which is hard to justify on the hot path. Could you make the new logic run only when the option is enabled? Could you also add a test for empty input?

**B** Thanks for the PR! I agree with the approach, but this change adds an extra memory allocation for every caller, which is hard to accept on the hot path. Could you make the new logic run only when the option is enabled? Could you also add a test for empty input?

## 6（开源社区）
这个问题我们讨论过好几次了，结论是不打算支持。不是说需求不合理，是维护成本太高，我们就三个人。如果你愿意做成插件，我们可以把需要的接口开放出来，也会在文档里放链接。

**A** We’ve discussed this a few times, and we’ve decided not to support it. It’s not that the request is unreasonable, but it would be too much for the three of us to maintain. If you’re willing to build it as a plugin, we can expose the APIs you need, and we’ll link to it in the docs.

**B** We’ve discussed this a few times, and we’ve decided not to support it. It’s a reasonable request, but it would be too much for a team of three to maintain. If you’re willing to build it as a plugin, we can expose the APIs you need, and we’ll link to it in the docs.

## 7（公开发帖）
做了两年的小工具今天终于发布了。起因特别简单：我每天要写很多英文邮件，每次都在翻译软件和邮箱之间来回切。现在选中中文按一个键就行。免费，开源，代码都在 GitHub 上，欢迎来挑毛病。

**A** I finally released the little tool I’ve been working on for two years today! It started with a simple frustration: I write a lot of emails in English every day, and I kept switching back and forth between my inbox and a translation app. Now I just highlight the Chinese text and press a key.

It’s free and open source, and all the code is on GitHub. Give it a try and tell me what could be better!

**B** I finally released the little tool I’ve been working on for two years today! It started with a really simple frustration: I write a lot of emails in English every day, and I kept switching back and forth between my email and a translation app. Now I just highlight the Chinese text and press a key.

It’s free and open source, and all the code is on GitHub. Feel free to tell me what could be better!

**C** Today I finally released the little tool I’ve been working on for two years! It started with a simple frustration: I write a lot of emails in English every day, and I kept switching back and forth between my inbox and a translation app. Now I just highlight the Chinese text and press a key.

It’s free and open source, and all the code is on GitHub. Give it a try and tell me what could be better!

## 8（公开发帖）
今天我们决定关掉这个产品。做了四年，有三千多个付费用户，但一直没找到能养活团队的办法。数据可以导出到六月底，没用完的年费会按天退。谢谢每一个陪我们走过来的人，对不起没能走得更远。

**A** Today we decided to shut down this product. We’ve spent four years working on it and have more than 3,000 paying users, but we never found a way to support the team.

You can export your data through the end of June. We’ll refund the unused portion of annual subscriptions, prorated by the day.

Thank you to everyone who’s been with us along the way. We’re sorry we couldn’t keep it going.

**B** Today we decided to shut down this product. We’ve spent four years building it and have more than 3,000 paying users, but we never found a way to bring in enough revenue to support the team.

You can export your data through the end of June. We’ll refund the unused portion of annual subscriptions, prorated by the day.

Thank you to everyone who’s been with us along the way. We’re sorry we couldn’t keep it going.

## 9（同事）
老板，我想申请调到海外那边的团队。在现在这个组三年了，业务都熟了，带的两个新人也能独立干活，交接不会有问题。我一直想做面向海外用户的产品，那边也正好缺后端。您看能不能帮我推荐一下？

**A** Hi, I’d like to apply for a transfer to the overseas team. I’ve been on this team for three years and know the business well. The two new hires I’ve been mentoring can now work independently, so the handoff should go smoothly.

I’ve always wanted to work on products for users overseas, and that team happens to be looking for a backend engineer. Would you be willing to recommend me for the role?

**B** Hi, I’d like to apply for a transfer to the overseas team. I’ve been on this team for three years and know the business well. The two new hires I’ve been mentoring can now work independently, so the handoff won’t be a problem.

I’ve always wanted to work on products for users overseas, and that team happens to need a backend engineer. Would you be willing to recommend me?

**C** Hi, I’d like to apply for a transfer to the overseas team. I’ve been on this team for three years and know the business well. The two new hires I’ve been mentoring can now work independently, so the handoff will go smoothly.

I’ve always wanted to work on products for users overseas, and that team happens to be looking for a backend engineer. Would you be willing to recommend me for the role?

## 10（客户）
李经理，发票的事跟您确认一下：合同金额是12万，你们已经付了一半，剩下6万按合同应该是验收后十五天内付。验收单是3月2号签的，到今天已经过了二十天了。麻烦您帮忙催一下财务，有什么问题随时跟我说。

**A** Dear Manager Li,

I wanted to follow up on the invoice. The total contract amount is 120,000, and you’ve already paid half. Under the contract, the remaining 60,000 was due within 15 days of acceptance. The acceptance form was signed on March 2, and it’s now been 20 days since then.

Could you please follow up with your finance team about the payment? If there are any issues, please feel free to let me know.

**B** Dear Mr. Li,

I wanted to follow up on the invoice. The total contract amount is 120,000, and you’ve already paid half. Under the contract, the remaining 60,000 was due within 15 days of acceptance. The acceptance form was signed on March 2, and it’s now been 20 days since then.

Could you please follow up with your finance team about the payment? If there are any issues, please feel free to let me know.

**C** Dear Manager Li,

I wanted to follow up on the invoice. The total contract amount is 120,000, and you’ve already paid half. Under the contract, the remaining 60,000 was due within 15 days of acceptance. The acceptance form was signed on March 2, and it’s now been 20 days since then.

Could you please follow up with your finance team about the payment? If there are any issues, please feel free to let me know at any time.

## 11（客户）
您提的退款要求我们核实过了。产品是因为进水坏的，不在保修范围内，所以没办法全额退。考虑到您是老客户，我们可以只收零件的成本帮您修好，大概两百块，或者您以旧换新，抵三百。您看哪个更合适？

**A** We’ve reviewed your refund request and confirmed that the product stopped working due to water damage. Since water damage isn’t covered under the warranty, we’re unable to offer a full refund.

Because you’ve been a customer for a long time, we can offer to repair it for just the cost of the parts, which would be about 200 yuan. Alternatively, you can trade it in for a 300 yuan credit toward a new one.

Which option would work better for you?

## 12（同事）
周五的事故复盘我先说结论：不是谁的锅，是流程漏了一步。灰度的时候监控是绿的，因为告警阈值配成了生产的十倍。接下来两件事，一是阈值统一放到配置中心，二是灰度必须有人盯满半小时。大家有补充的直接在文档里写。

**A** I’ll start with the takeaway from Friday’s incident review: this wasn’t anyone’s fault—a step was missing from the process. The dashboards stayed green during the canary rollout because the alert thresholds were set to 10 times the production values.

Two follow-ups: first, move all alert thresholds into the central configuration service. Second, someone must monitor every canary rollout for a full 30 minutes.

If you have anything to add, put it directly in the doc.

**B** I’ll start with the takeaway from Friday’s incident review: this wasn’t anyone’s fault—the process was missing a step. Monitoring showed green during the canary rollout because the alert thresholds were set to 10 times the production values.

Two follow-ups: first, move all alert thresholds into the central configuration service. Second, someone must monitor every canary rollout for a full 30 minutes.

If you have anything to add, put it directly in the doc.

**C** I’ll start with the takeaway from Friday’s incident review: this wasn’t anyone’s fault—we missed a step in the process. The dashboards stayed green during the canary rollout because the alert thresholds were set to 10 times the production values.

Two follow-ups: first, move all alert thresholds into the central configuration service. Second, someone must monitor every canary rollout for a full 30 minutes.

If you have anything to add, put it directly in the doc.

## 13（同事）
跟大家同步一下，小陈这周五是最后一天，去创业了。支付这块以后找小林，历史问题小陈说走了以后微信上也能问。周五晚上一起吃个饭，想去的在群里接龙，地方我来订。

**A** Quick update, everyone: This Friday is Xiao Chen’s last day. They’re leaving to start their own business. Going forward, please reach out to Xiao Lin for anything payments-related. Xiao Chen said you can still ping them on WeChat after they leave if you have questions about anything that came up before they left.

Let’s grab dinner together on Friday night. If you’d like to come, add your name to the list in the group chat, and I’ll book a place.

**B** Quick update, everyone: This Friday is Xiao Chen’s last day. They’re leaving to start their own business. Going forward, please reach out to Xiao Lin for anything payments-related. Xiao Chen said you can still ping them on WeChat after they leave if you have questions about past issues.

Let’s grab dinner together on Friday night. If you’d like to come, add your name to the list in the group chat, and I’ll book a place.

## 14（客户）
上次见面您提到仓库盘点总是对不上，我回去想了想，问题可能不在系统，在入库那一步没有扫码。我们给另一家做建材的客户改过这个流程，三个月以后误差从5%降到不到1%。下周我可以带同事过去看一下现场，不收费，您看行吗？

**A** When we last met, you mentioned that your warehouse inventory counts never seem to match what’s in the system. I gave it some thought afterward, and the issue might be that items aren’t being scanned when they’re received, rather than a problem with the system itself.

We changed the receiving process for another client in the building materials business, and three months later, their inventory discrepancy rate had dropped from 5% to under 1%.

I can bring a colleague by next week to take a look at your warehouse, at no charge. Would that work for you?

## 15（公开发帖）
招人。我们是个八个人的小团队，做给牙科诊所用的软件，去年开始盈利了。找一个能独当一面的后端，用 Go，远程也行，但每个月要来杭州待两天。不加班，工资不低于你现在的。简历发我邮箱，我每封都会回。

**A** We’re hiring! We’re a small team of eight building software for dental clinics, and we became profitable last year.

We’re looking for a Go backend engineer who can take ownership and work independently. Remote is fine, as long as you can spend two days a month in Hangzhou. No overtime, and we’ll at least match your current salary.

Email me your résumé. I’ll reply to every email.

**B** We’re hiring! We’re a small team of eight building software for dental clinics, and we became profitable last year.

We’re looking for a Go backend engineer who can take ownership and work independently. Remote is fine, but you’ll need to spend two days a month in Hangzhou. No overtime, and we’ll at least match your current salary.

Email me your résumé. I’ll reply to every email.

## 16（开源社区）
下个大版本会去掉对 Windows 10 的支持。原因是新的渲染后端依赖的接口只有 Windows 11 有，两套都维护我们做不过来。旧版本还会修一年的安全问题。如果你的公司还卡在 Windows 10 上，请在这里说一下情况，我们想知道影响面有多大。

**A** The next major release will drop support for Windows 10. The new rendering backend relies on APIs that are only available on Windows 11, and we don't have the capacity to maintain both backends.

The previous version will continue to receive security fixes for another year. If your company is still stuck on Windows 10, please tell us a bit about your situation in this thread. We'd like to get a sense of how widespread the impact will be.

**B** The next major release will drop support for Windows 10. The new rendering backend relies on APIs that are only available on Windows 11, and we don't have the capacity to maintain both backends.

The older release will continue to receive security fixes for another year. If your company is still stuck on Windows 10, please tell us a bit about your situation in this thread. We'd like to get a sense of how widespread the impact will be.

**C** The next major release will drop support for Windows 10. The new rendering backend relies on APIs that are only available on Windows 11, and we don't have the capacity to maintain both backends.

The current release will continue to receive security fixes for another year. If your company is still stuck on Windows 10, please tell us a bit about your situation in this thread. We'd like to get a sense of how widespread the impact will be.

## 17（开源社区）
我花了一个周末才查出来，这个崩溃其实不是你们的问题，是显卡驱动在休眠唤醒之后返回了一个失效的句柄。不过你们这边可以判断一下，重建一次就好了。我本地这么改了之后跑了三天没再崩，需要的话我提个 PR。

**A** It took me a weekend to track this down, but the crash isn’t actually on your end: the graphics driver returns an invalid handle after the system wakes from sleep. You can work around it by checking whether the handle is valid and recreating it if needed.

I made that change locally and ran it for three days without another crash. Happy to open a PR if you’d like.

**B** It took me a weekend to track this down, but the crash isn’t actually on your end: the graphics driver returns an invalid handle after the system wakes from sleep. You can work around it by checking whether the handle is valid and recreating it once if needed.

I made that change locally and ran it for three days without another crash. Happy to open a PR if you’d like.

## 18（客户）
孙总，合同我们法务看完了，大部分都没问题，有两条想再商量一下。第一，违约金20%偏高，行业里一般是5%到10%。第二，源代码归你们可以，但里面用到我们自己的基础组件，这部分只能授权使用。其他的我们这周就能签。

**A** Mr. Sun,

Our legal team has finished reviewing the contract. Most of it looks good, but there are two points we’d like to discuss further:

1. The 20% penalty for breach of contract is a bit high. The industry norm is 5% to 10%.
2. We’re fine with you owning the source code, but it includes some of our own underlying components. We can license those components to you, but we can’t transfer ownership of them.

Everything else looks good, and we can sign this week.

**B** Mr. Sun,

Our legal team has finished reviewing the contract. Most of it looks good, but there are two points we’d like to discuss:

1. The 20% penalty for breach of contract is a bit high. The industry norm is 5% to 10%.
2. We’re fine with you owning the source code, but it includes some of our own underlying components. We can license those components to you, but we can’t transfer ownership of them.

Everything else looks good, and we can sign this week.

**C** Mr. Sun,

Our legal team has finished reviewing the contract. Most of it looks good, but there are two points we’d like to discuss:

1. The 20% penalty for breach of contract is a bit high. The industry norm is 5% to 10%.
2. We’re fine with you owning the source code, but it includes some of our own underlying components. We can license those components to you, but we can’t transfer ownership of them.

Everything else looks good, and we’re ready to sign this week.

## 19（同事）
你昨天在会上说测试没跟上，这话我不太认同。需求是上周四才定下来的，中间还改了两次，测试同学周末都在加班。延期的原因大家可以一起看，但不能就这么把责任推给他们。下次有这种判断，先私下跟我对一下。

**A** I didn’t quite agree with what you said in yesterday’s meeting about testing not keeping up. The requirements weren’t finalized until last Thursday, and they changed twice after that. The testing team worked overtime over the weekend. We can look at what caused the delay together, but we can’t just pin it on them. Next time, please check in with me privately before making that kind of assessment in a meeting.

**B** I didn’t quite agree with what you said in yesterday’s meeting about testing not keeping up. The requirements weren’t finalized until last Thursday, and they changed twice after that. The testing team worked overtime over the weekend. We can look at what caused the delay together, but we can’t just pin it on them. Next time, please check in with me privately before making that kind of assessment.

**C** I don’t quite agree with what you said in yesterday’s meeting about testing not keeping up. The requirements weren’t finalized until last Thursday, and they changed twice along the way. The testing team worked overtime over the weekend. We can look at what caused the delay together, but we can’t just pin it on them. Next time, please check in with me privately before making that kind of assessment.

## 20（公开发帖）
昨天那条关于远程办公的帖子我说得太绝对了，删了怕大家以为我心虚，就在这里更正一下：我的数据只来自我们自己公司，四十来个人，不能说明远程就是效率低。谢谢几位认真反驳的朋友，学到了。

**A** I was too sweeping in yesterday’s post about remote work. I don’t want to delete it and make it look like I’m trying to hide something, so here’s a correction: My data came from just one company—our own—and we’re only about 40 people. That’s not enough to conclude that remote work is less productive. Thanks to those of you who took the time to push back thoughtfully. I learned something.

**B** I was too sweeping in yesterday’s post about remote work. I’m worried that if I delete it, people will think I have something to hide, so here’s a correction: My data came from just one company—our own—and we’re only about 40 people. That’s not enough to conclude that remote work is less productive. Thanks to those of you who took the time to push back thoughtfully. I learned something.

## 21（客户）
您好，我是上周展会上跟您聊过的小周，做工业相机的。您当时说产线上反光的金属件总是漏检，我回来拿类似的样品试了一下，换成环形偏振光以后基本能检出来，照片放在附件里了。如果您感兴趣，可以寄几个真实的件给我，我免费帮您测。

**A** Hello,

This is Xiao Zhou. I work with industrial cameras, and we spoke at the trade show last week. You mentioned that your inspection system was repeatedly missing reflective metal parts on your production line.

After the show, I ran some tests with similar samples. Switching to polarized ring lighting made detection much more reliable. I’ve attached the photos so you can see the results.

If you’re interested, feel free to send me a few parts from your production line. I’d be happy to test them for you at no charge.

**B** Hello,

This is Xiao Zhou. I work with industrial cameras, and we spoke at the trade show last week. You mentioned that your inspection system was repeatedly missing reflective metal parts on your production line.

After the show, I ran some tests with similar samples. After switching to polarized ring lighting, I could detect the parts most of the time. I’ve attached the photos so you can see the results.

If you’re interested, feel free to send me a few parts from your production line. I’d be happy to test them for you at no charge.

**C** Hello,

This is Xiao Zhou. I work with industrial cameras, and we spoke at the trade show last week. You mentioned that your inspection system was repeatedly missing reflective metal parts on your production line.

After the show, I ran some tests with similar samples. After switching to polarized ring lighting, I was able to detect the parts in most cases. I’ve attached the photos.

If you’re interested, feel free to send me a few parts from your production line. I’d be happy to test them for you at no charge.

**D** Hello,

This is Xiao Zhou. I work with industrial cameras, and we spoke at the trade show last week. You mentioned that your inspection system was repeatedly missing reflective metal parts on your production line.

After the show, I ran some tests with similar samples. With polarized ring lighting, I was able to detect the parts in most cases. I’ve attached the photos so you can see the results.

If you’re interested, feel free to send me a few parts from your production line. I’d be happy to test them for you at no charge.

## 22（同事）
预算批下来了，但是砍了三分之一。我的想法是人不动，云资源省一省：测试环境晚上关掉，日志只留三十天，这两项差不多就能补上缺口。明天上午十点我们过一下，想反对的带着数字来。

**A** The budget was approved, but it was cut by a third. My proposal is to keep staffing as is and cut cloud costs: shut down the test environment at night and keep logs for only 30 days. Those two changes should cover most of the shortfall.

Let’s go over it tomorrow at 10 a.m. If you disagree, bring numbers.

**B** The budget was approved, but it was cut by a third. My proposal is to keep staffing as is and cut cloud costs: shut down the test environment at night and keep logs for only 30 days. Those two changes should just about close the gap.

Let’s go over it tomorrow at 10 a.m. If you disagree, bring numbers.

**C** The budget was approved, but it was cut by a third. My proposal is to keep staffing as is and cut cloud costs: shut down the test environment at night and keep logs for only 30 days. Those two changes should be enough to close the gap.

Let’s go over it tomorrow at 10 a.m. If you disagree, bring numbers.

## 23（公开发帖）
很多人问我怎么坚持写了十年博客。其实没坚持，中间断过两年。后来想通了，写给自己看就行，不用每篇都有用。现在一个月写一篇，写不出来就不写，反而一直写下来了。

**A** A lot of people ask me how I’ve managed to blog for ten years. The truth is, I didn’t—I took two years off along the way. Eventually I realized it was fine to write just for myself—not every post had to be useful. Now I write one post a month, and if I can’t get anything down, I skip it. Funny enough, that’s what’s kept me going.

**B** A lot of people ask me how I’ve managed to blog for ten years. The truth is, I didn’t stick with it the whole time—there was a two-year gap along the way. Eventually I realized it was fine to write just for myself—not every post had to be useful. Now I write one post a month, and if I can’t get anything down, I skip it. Funny enough, that’s what’s kept me going.

**C** A lot of people ask me how I’ve managed to blog for ten years. The truth is, I didn’t keep it up the whole time—I took two years off along the way. Eventually I realized it was fine to write just for myself—not every post had to be useful. Now I write one post a month, and if I can’t get anything down, I skip it. Funny enough, that’s what’s kept me going.

**D** A lot of people ask me how I’ve managed to blog for ten years. The truth is, I took two years off along the way. Eventually I realized it was fine to write just for myself—not every post had to be useful. Now I write one post a month, and if I can’t get anything down, I skip it. Funny enough, that’s what’s kept me going.
