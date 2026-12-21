# 爱发电订单号解锁赞助版

[返回需求索引](../README.md) · 2026-12-21

微软商店两次没批 `unvirtualizedResources`，商店版 2026-12-16 停售。赞助改在爱发电电铺卖一次性商品「格律 赞助版」（¥18），2026-12-21 创作者认证已通过。买家在程序里输入爱发电订单号，验证通过后解锁「关于」页的感谢特效，功能和免费版完全相同。

本文只是方案，Max 确认后再开发。分支 `claude/afdian-unlock-8556aa`，起点为 `main` 的 8c935e3。

## 已定的方向

Max 于 2026-12-09、12-16、12-21 定：

- 用户在程序里输入订单号，程序发给自己的验证服务。服务调用爱发电开放接口 `query-order` 按订单号查单，确认买的是「格律 赞助版」电铺商品并已付款，返回签名凭证。程序用内置公钥验签，把凭证存到本地，之后离线也认。
- 不用 webhook，不用数据库，不绑设备，不限激活次数。
- 验证服务放在阿里云函数计算 3.0 的中国香港地域：国内访问稳定，不用 ICP 备案。
- 爱发电 token 不能放进程序。买家大多在国内，只用微信、支付宝付款。
- 官网和程序里的「支持作者」都指向官网 `#sponsor`，再由官网链到电铺。以后换渠道只改官网。

## 整体流程

```text
格律「关于」页 ──POST 订单号──▶ 验证服务（函数计算 香港）──query-order──▶ 爱发电开放接口
       ▲                              │ 核对商品、状态、金额
       └────── 签名凭证（ECDSA P-256）◀─┘ 用私钥签发
  内置公钥验签 → 存 sponsor-license.json → 以后每次启动离线验签
```

## 1. 爱发电开放接口

以官方开发者文档为准：<https://afdian.com/p/9c65d9cc617011ed81c352540025c377>。正文由前端脚本渲染，本次经 `https://ifdian.net/api/post/get-detail?post_id=9c65d9cc617011ed81c352540025c377` 读取，`afdian.com` 的同一接口返回相同内容。文档更新记录的最近一条是 2025-08-14。

### 请求与签名

- 地址：文档中所有开放接口都写在 `https://ifdian.net/api/open/` 下，查单为 `https://ifdian.net/api/open/query-order`。请求体可用 JSON 或表单，返回 JSON。
- 请求体有四个字段：
	- `user_id`：开发者后台（`https://afdian.com/dashboard/dev`）显示的创作者 ID。
	- `params`：接口参数序列化后的 **JSON 字符串**，例如 `"{\"out_trade_no\":\"2026…\"}"`。
	- `ts`：秒级 Unix 时间戳。
	- `sign`：签名。
- 签名：`sign = md5(token + "params" + params + "ts" + ts + "user_id" + user_id)`，按小写十六进制输出。键按字母顺序排列，中间不加分隔符；token 只参与计算，不随请求发送。
	- 文档示例：`md5('123params{"a":333}ts1624339905user_idabc')` 等于 `a4acc28b81598b7e5d84ebdc3e91710c`，已在本机用 Node 复算一致，作为服务端的测试向量。
- `ts` 与爱发电服务器的时间最多相差 3600 秒，超出返回 400002。
- `query-order` 的参数：
	- `out_trade_no`：按订单号查，多个用英文逗号分隔。
	- `page`：分页，按创建时间倒序。
	- `per_page`：每页 1～100 条，默认 50。
	- 文档没有说明 `out_trade_no` 能否和 `page` 同时使用。服务只传 `out_trade_no`。
- 查到的只有本创作者收到的订单，查不到别人电铺的订单。
- 另有 `ping` 接口（`/api/open/ping`）验证签名，正确时返回 `em: "pong"`。

### 返回字段

返回格式为 `{"ec":200,"em":"","data":{"list":[…],"total_count":…,"total_page":…}}`，`ec` 为 200 表示成功。错误码：

| ec | 含义 |
| --- | --- |
| 400001 | 参数不完整 |
| 400002 | `ts` 过期（允许 3600 秒误差） |
| 400003 | `params` 不是合法的 JSON 字符串 |
| 400004 | 找不到有效的 token |
| 400005 | 签名校验失败，`data.debug.kv_string` 给出参与签名的字符串，供核对 |

`data.list` 中每个订单的字段：

| 字段 | 含义 | 本需求怎么用 |
| --- | --- | --- |
| `out_trade_no` | 订单号 | 必须和用户输入的完全相同 |
| `plan_id` | 方案 ID，自选金额时为空 | 必须等于赞助版商品的 ID |
| `product_type` | 0 是常规方案，1 是售卖方案 | 必须为 1 |
| `status` | 2 表示交易成功 | 必须为 2 |
| `total_amount` | 实付金额，使用兑换码时为 `0.00` | 默认要求不低于 18.00，见下文 |
| `show_amount` | 显示金额，打折时为折前价 | 不用 |
| `sku_detail` | 售卖方案的规格，含 `sku_id`、`count`、`name`、`album_id`、`pic` | 商品只有一个规格时不检查，多规格时再按 `sku_id` 区分 |
| `redeem_id` | 兑换码 ID | 是否接受兑换码订单见待定问题 1 |
| `user_id`、`user_private_id` | 买家 ID | 不用，不记录 |
| `month`、`discount`、`remark`、`custom_order_id`、`title` | 月数、折扣、备注、自定义信息、订单描述 | 不用，不记录 |
| `address_person`、`address_phone`、`address_address` | 收件信息 | 不用，不记录 |

查询方案的接口 `query-plan` 中，方案类型分为订阅、商品、捆绑包、自选包和售票，分别用 0～4 表示，电铺商品为 1。文档没有给出电铺商品 ID 和 `plan_id` 的对应关系。Max 建好商品后，用测试订单返回的 `plan_id` 核对。

### 识别赞助版订单

列表里 `out_trade_no` 与输入完全相同的那一条（不直接取第一条），同时满足以下条件才算赞助版：

1. `status == 2`。
2. `product_type == 1`。
3. `plan_id` 在环境变量 `AfdianPlanId` 中（逗号分隔，以后加规格或换商品时改配置，不改代码）。
4. `total_amount` 换算成分后不低于环境变量 `AfdianMinAmount`（默认 `18.00`）。价格不写死在代码里，打折时改配置即可。

查不到为 `not_found`。查到了但不是赞助版商品为 `wrong_product`，例如按月发电。`status` 不是 2 为 `not_paid`。文档只定义了 2 是交易成功，没有说明退款后的状态，见待定问题 2。

### 两个域名

- 文档当前使用 `ifdian.net`。`afdian.com` 在 2026-03 曾因备案问题在境内打不开，04-01 恢复。`afdian.net` 已无法解析，本次请求返回 ENOTFOUND。
- 服务先请求 `https://ifdian.net/api/open/query-order`，遇到网络错误、超时或 HTTP 5xx 时改用 `https://afdian.com/api/open/query-order`，各等 4 秒。爱发电返回了 `ec`（无论是否成功）时不再换域名。服务在香港访问，境内拦截一般不影响服务，换域名只应对单个域名失效。
- 客户端不直接访问爱发电。商品页和主页链接只出现在官网上，用 `ifdian.net`（主页 `https://ifdian.net/a/mizepeng`）。

## 2. 验证服务（函数计算 3.0，中国香港）

### 运行时

推荐内置运行时 **Node.js 20**（`nodejs20`）：

- 只用 `node:crypto`（MD5、ECDSA P-256 签名）和内置 `fetch`，不引入任何 npm 包，代码包只有几个文件。
- 函数计算 3.0 的内置运行时中，.NET 只有 .NET Core 3.1。要用 .NET 10，就得走自定义运行时或镜像，冷启动更慢，打包更麻烦。Python 标准库没有 ECDSA，要引入 `cryptography`。
- 风险：Node.js 20 上游已于 2026-04-30 结束支持。函数计算目前列出的标准运行时最高就是 Node.js 20，Node.js 22 只出现在 MCP 专用运行时里。代码不依赖 20 特有的功能，函数计算上线更新的版本后，只要在控制台切换运行时，代码不用改。服务只接收很小的 JSON，攻击面小。
- 本机测试用 Node 22（当前 v22.20.0），只用 Node 20 已有的接口。

### 接口约定

只有一个接口 `POST /v1/unlock`，请求和响应都是 JSON，响应头带 `Cache-Control: no-store`。

```http
POST /v1/unlock
Content-Type: application/json
User-Agent: Partita/1.25.0

{"order":"2026…"}
```

成功时返回 HTTP 200：`{"ok":true,"license":{…}}`，凭证格式见第 3 节。失败时返回 `{"ok":false,"error":"<代码>"}`，客户端按代码显示自己的双语提示，不显示服务端返回的文字：

| error | HTTP | 含义 |
| --- | --- | --- |
| `invalid_order` | 400 | 请求不是 JSON、超过 1 KB，或订单号格式不对 |
| `not_found` | 404 | 爱发电查不到这个订单 |
| `wrong_product` | 422 | 订单存在，但不是赞助版商品 |
| `not_paid` | 422 | 订单没有交易成功 |
| `rate_limited` | 429 | 请求太频繁 |
| `upstream_unavailable` | 502 | 两个域名都连不上，或爱发电返回非 200 的 `ec`（签名、token 配置有误时也走这里） |
| `server_error` | 500 | 环境变量缺失或其他内部错误 |

其他方法返回 405，其他路径返回 404。订单号格式：去掉首尾空白后为 16～40 位数字。文档示例订单号是 27 位，Max 说过订单号是以 2026 开头的一串数字。拿到真实订单后再收紧范围，客户端和服务端使用同一条规则。

### 域名

- 默认域名为 `https://<随机串>.cn-hongkong.fcapp.run`。官方说明：
	- 内置域名仅用于测试，不要用于线上对外服务。
	- 响应强制带 `Content-Disposition: attachment`。浏览器会下载响应，程序调用不受影响。
	- 背后的 IP 会变化。
	- 2024-06-10 起禁止下载 APK。2025-04-01 起禁止跳转到站外。平台还会抽查并记录对匿名域名的调用。
- 自定义域名：中国香港和海外地域的函数绑定自定义域名**不需要备案**。
	- DNS 加一条 CNAME，指向 `<账号ID>.cn-hongkong.fc.aliyuncs.com`。
	- HTTPS 证书可以用阿里云 SSL 证书，也可以手动上传 PEM。
	- 自定义域名可以开 WAF 和 CDN（本服务不需要）。
- 地址写进客户端后，旧版本就一直访问它，以后很难再换。所以**推荐一开始就绑定自定义域名**，例如 `api.<Max 的域名>`，并设置证书到期提醒。证书过期后，新用户就无法解锁了。Max 没有域名时可以先用默认域名，见待定问题 4。

### 规格、费用和冷启动

- 配置：
	- 规格选控制台允许的最低档，例如 0.1 vCPU、128 MB，以控制台可选范围为准。
	- 执行超时 15 秒。
	- 实例上限设为 2。内置运行时的单实例并发度固定为 1。
	- 最小实例数为 0。
- 计费采用 CU 加公网流出流量。第 1 档单价 0.00011 元/CU（每地域每月 0 到 2 亿 CU）。官网折扣价的活动期限是 2024-08-27 到 2026-08-27，现在已经结束。
	- vCPU 每秒 1 CU，内存每 GB 每秒 0.15 CU，每次调用 0.0075 CU。
	- 按量计费精确到 1 毫秒。一小时内只要有调用，至少收 0.01 元。
	- 请求到达函数就计费，函数返回 4xx 也一样。网关层拒掉的请求不计费。
- 估算：假设每次按 1 秒计（含冷启动和查单），约 0.13 CU（vCPU 0.1、内存 0.019、调用 0.0075），即约 0.000014 元。1 万次验证约 0.14 元。加上「每个有调用的小时至少 0.01 元」，正常每月不到 1 元。
	- 首次开通的用户每月有 15 万 CU 试用额度，连续 3 个月。
	- 日志另由日志服务（SLS）计费，量很小。
- 被滥用时费用的上限：2 个实例整月满载，约 81 万 CU，也就是每月约 90 元。建议 Max 在费用中心设置预警。
- 冷启动：官方没有给出典型数值。内置 Node.js 运行时、无依赖的小函数，经验上不超过一秒，部署后实测并记回本方案。客户端总超时 20 秒，足够容下冷启动和两个域名各等 4 秒。
	- 设置最小实例数 1 可以免去冷启动。按 128 MB 闲置计算约 48,600 CU，每月约 5 元。先不开，嫌慢再开。

### 防滥用

- HTTP 触发器选「无需认证」：客户端不能持有密钥，所以加了认证也挡不住人。只开放 POST。
- 先拦掉不合格的请求：先查请求体大小、JSON 和订单号格式，不合格立即返回 400，不去查单。
- 按 IP 限流：从 HTTP 触发器事件取来源 IP（FC 3.0 事件的 `requestContext.http.sourceIp`，开发时对照文档核实）。在实例内存里计数，每个 IP 每分钟 5 次、每小时 30 次，每个实例每分钟总共 60 次。实例回收后计数清零，限流不精确，靠实例上限 2 兜底。
- 实例上限是费用的硬上限，超出的请求由平台按流控拒绝。
- 函数计算本身没有按 IP 限流的能力。WAF 要收费，暂时不用。

### 日志

- 开启函数计算的日志功能，写入 SLS，日志库保存 30 天。函数计算不另收费，SLS 按量计费。
- 每个请求记一行 JSON：结果代码、订单号尾 4 位、订单标记（`HMAC-SHA256(LogSalt, 订单号)` 取前 12 位十六进制）和耗时。
	- 订单标记不暴露订单号，但能统计同一订单被验证了多少次，见待定问题 3。
- **不记录**：完整订单号、token、`sign`、私钥、请求体原文、爱发电返回的原文（含买家 ID、收件信息、备注），以及 IP。
	- 平台自带的请求记录可能含来源 IP，隐私政策按「服务会收到 IP」来写。
- 出错时只记录错误类型和简短说明，不带请求内容。服务端测试会截获日志输出，断言里面没有完整订单号和 token。

### 代码放在哪

```text
server/sponsor-unlock/
	index.js        函数计算入口：解析 HTTP 触发器事件，返回 statusCode / headers / body
	unlock.js       校验、限流、查单、判定、签发（纯函数，注入 fetch、时间和配置，便于测试）
	afdian.js       爱发电签名、请求和换域名
	Pack.ps1        打部署用 zip 到 artifacts/sponsor-unlock/，文件开头写部署步骤
	test/*.test.js  node:test 单元测试，模拟爱发电响应，不联网
```

- 代码遵循 `.editorconfig`：JS 用 tab 缩进，`.ps1` 含中文时用 UTF-8 带 BOM。
- 不进安装包。CI（`build.yml` 只做 `dotnet build`）、`Build-Installer.ps1` 和签名都不受影响。
- 部署说明写在 `Pack.ps1` 开头，同时在 `docs/dev/setup-and-release.md` 加一节「赞助版验证服务」。

### 环境变量

函数计算的环境变量加密存储，所有变量合计不能超过 4 KB。名称以字母开头，统一只用字母和数字，不用下划线，以免触到控制台的校验规则。下表中的值都由 Max 在控制台填写，不进仓库，也不交给 agent。

| 名称 | 内容 | 是否机密 |
| --- | --- | --- |
| `AfdianUserId` | 开发者后台的 `user_id` | 否，但同样只由 Max 配置 |
| `AfdianToken` | 开发者后台的 API token | **是** |
| `AfdianPlanId` | 赞助版商品的 `plan_id`，可逗号分隔多个 | 否 |
| `AfdianMinAmount` | 最低实付金额，默认 `18.00` | 否 |
| `SignKeyId` | 当前签发用的密钥编号，例如 `k1` | 否 |
| `SignPrivateKey` | 签发私钥，PKCS#8 DER 的 Base64 单行，约 184 个字符 | **是** |
| `LogSalt` | 日志订单标记用的随机串 | 是 |
| `AllowRedeem` | 是否接受兑换码订单，默认关，见待定问题 1 | 否 |

- 不用密钥管理服务（KMS）：函数计算没有直接接入 KMS，要自己在代码里调接口，还要另付费。账号只有 Max 一人使用，建议开启 MFA。以后有子账号时再迁到 KMS。
- 函数不调用阿里云接口。控制台若提供「默认凭证注入」（把 STS 临时凭证注入环境变量），就关掉。

### 部署

一律由 Max 在阿里云控制台操作，本机不存阿里云 AccessKey。agent 只负责打包和事后用公开地址自测。

1. 开通函数计算 3.0（和 OSS 用同一个阿里云账号），地域选中国香港。
2. 创建事件函数：
	- 运行时 Node.js 20，处理程序 `index.handler`。
	- 规格、超时、实例上限按上文设置。
	- 上传 `Pack.ps1` 打出的 zip。
3. 填写上表中的环境变量。
4. 创建 HTTP 触发器：无需认证，方法只开 POST。
5. 开启日志，日志库保存 30 天。在费用中心设置预警。
6. （选用自定义域名时）添加 CNAME 和证书，把路由 `/v1/*` 指向这个函数。
7. 自测（agent 可做，不需要任何凭据）：
	- 发一个格式正确但不存在的订单号，期望 `not_found`。这说明 token 和签名都配对了，配错会返回 `upstream_unavailable`。
	- 再发一个格式错误的订单号，期望 `invalid_order`。
8. 把正式地址告诉开发会话，写进客户端。

以后更新代码只需重新上传 zip，环境变量保持不变。

## 3. 密钥与凭证

### 分工

- 爱发电 token 和签名私钥只存在两处：Max 本机的离线备份，以及函数的环境变量。不进程序，不进仓库，也不交给 agent。
- 公钥写进程序，公开没关系。

### 生成密钥对的脚本

`tools/New-SponsorKey.ps1`，由 Max 在自己的终端运行，需要 PowerShell 7（本机已装 7.7.1，PowerShell 5.1 自带的 .NET Framework 导不出 PKCS#8）。

- 用 .NET 的 `ECDsa.Create(ECCurve.NamedCurves.nistP256)` 生成密钥对，不引入第三方依赖。
- 私钥导出成 PKCS#8 DER，按 Base64 写入 Max 指定的仓库外目录（默认 `$HOME\Partita-secrets\`）。目标在仓库内时，脚本拒绝写入。
- 公钥导出成 SubjectPublicKeyInfo DER，按 Base64 打印到终端，连同密钥编号一起发给开发会话。
- 私钥不打印。加 `-CopyPrivateKey` 时复制到剪贴板，方便粘贴进函数的环境变量。
- 同时生成 `LogSalt`，写进同一个目录。
- **一次生成 `k1`、`k2` 两对**：`k1` 签发，`k2` 只做离线备份。两个公钥都写进程序。`k1` 泄露或丢失时，服务端立即改用 `k2`，已发布的客户端都认。之后的版本再停用 `k1`。只生成一对的话，丢了私钥就得等用户升级到带新公钥的版本，在那之前新用户都无法解锁。
- 提醒 Max 另存一份到密码管理器或其他离线介质。

### 算法

ECDSA P-256 + SHA-256，签名采用 IEEE P1363 格式（r‖s，64 字节）。

- 服务端：`crypto.sign('sha256', 数据, { key, dsaEncoding: 'ieee-p1363' })`。
- 客户端：.NET 内置的 `ECDsa.ImportSubjectPublicKeyInfo` 加 `VerifyData(数据, 签名, HashAlgorithmName.SHA256)`，默认就是 P1363 格式。
- 公钥 91 字节、私钥 138 字节、签名 64 字节，已在本机核对。

### 凭证格式

服务返回的 `license`，客户端原样存成 `sponsor-license.json`：

```json
{
  "format": 1,
  "keyId": "k1",
  "order": "2026…",
  "product": "<plan_id>",
  "issuedAt": "2026-12-21T08:00:00Z",
  "signature": "<Base64，64 字节>"
}
```

- 签名内容不依赖 JSON 的排版和属性顺序，做法和更新清单相同。下列各行以 LF 分隔，UTF-8 编码，末尾不加换行：

```text
Partita/sponsor/v1
<keyId>
<order>
<product>
<issuedAt>
```

- 首行用作用途前缀，同一把私钥签的其他内容不能冒充凭证。
- `order` 保存完整订单号，只存在用户本机，方便用户自己核对，也方便以后需要时按订单停用（见待定问题 2、3）。界面只显示尾 4 位。
- `product` 只作记录，客户端不检查，换商品时不用改程序。
- `issuedAt` 只作记录。凭证**不设有效期**（Max 定的离线也认）。所谓「过期」指签发它的密钥已被客户端停用。
- 客户端判定有效的条件：
	- `format == 1`。
	- `keyId` 在内置公钥表里，且没有停用。
	- `order` 格式正确。
	- 签名验证通过。

## 4. 客户端

### 新增和修改的代码

| 文件 | 内容 |
| --- | --- |
| `Core/SponsorLicense.cs`（新） | 凭证的解析、验签、读写。内置公钥表 `k1`、`k2` 和停用名单。保存时先写临时文件，再替换原文件 |
| `Core/Sponsor.cs`（新） | `IsActive = StoreEdition.IsStore \|\| SponsorLicense.Current != null`。`Changed` 事件。`OpenSponsorPage()` 按界面语言打开官网 `#sponsor`（中文 `https://mizepeng.github.io/partita/#sponsor`，英文 `/partita/en/#sponsor`），打不开时把链接显示出来，替代 v1.21.0 的 `StoreEdition.OpenStorePage` |
| `Services/SponsorUnlock.cs`（新） | 调用验证服务。独立的 `HttpClient`，走系统代理，`User-Agent` 为 `Partita/<版本>`。总超时 20 秒，响应上限 16 KB。把结果映射成枚举 |
| `Core/L.Sponsor.cs`（新） | 本需求的全部双语文字，`T(中文, 英文)` |
| `Views/SettingsWindow.xaml` | 「关于」页新增解锁卡片，恢复导航栏底部的「支持作者」按钮 |
| `Views/SettingsWindow.Sponsor.cs` | 解锁卡片的交互。感谢特效的开关改成 `Sponsor.IsActive` |
| `Views/SettingsWindow.xaml.cs` | 构造函数里把「换更新卡片」（只限商店版）和「初始化感谢特效」（赞助版或已解锁）拆开。`WndProc` 的条件改成「感谢特效已初始化」 |
| `Services/FenceManager.cs` | 托盘菜单恢复「支持作者（赞助版）…」，只在 `!Sponsor.IsActive` 时显示 |
| `App.xaml.cs` | 启动日志加一句「赞助版：已解锁（订单尾号 1234）」或「凭证无效：原因」 |

- 地址写成常量，等 Max 定下域名后写入。测试时通过注入 `HttpMessageHandler` 替换，不读外部配置。
- 结果枚举：`Success`、`InvalidOrder`、`NotFound`、`WrongProduct`、`NotPaid`、`RateLimited`、`UpstreamUnavailable`、`ServerError`、`NetworkError`、`BadResponse`。按 CS8509 的约定，用 switch 表达式列出全部值，不写 default。
- 收到凭证先验签，并核对其中的 `order` 等于用户输入的订单号，通过后才保存。签名不对或订单号不一致都算 `BadResponse`。

### 凭证存在哪

- 存在数据目录下的 `sponsor-license.json`：免费版是 `%APPDATA%\MyDesktop`，`--data` 测试实例是指定目录，商店版按 `StoreEdition.ChooseDataDir`。
- 不放进 `settings.json`，原因有三：
	- 恢复备份或从文件恢复配置时会整份替换 `settings.json`，凭证不能跟着丢。`SettingsBackup` 只处理 `backups` 目录下按时间命名的文件，不会碰这个文件。
	- 把配置导出给别人时，不会顺带把凭证交出去。
	- `settings.json` 损坏、从 `.bak` 恢复时，不影响解锁状态。
- **持久化的键保持兼容**：文件名 `sponsor-license.json`、各字段名和签名前缀 `Partita/sponsor/v1` 定下后不改。以后的格式只增加 `format` 版本，新版程序仍要认 `format: 1`。
- 每次启动读取时都重新验签，不缓存「已验证」标记，改文件伪造不了。验不过时视为未解锁，记日志，但保留文件不删：以后的版本可能会多认一把密钥。
- 卸载时选择删除配置，凭证也一起删除，重装后再输一次订单号即可。

### 「关于」页的界面

免费版未解锁时，在 `AboutCard` 下方、「更新」标题上方加一张卡片。商店版和已解锁的不显示这张卡片。

- 标题「已购买赞助版？」，提示文字「在爱发电『我的订单』里复制订单号，粘贴到这里。验证一次就行，之后不用联网。」
- 一个输入框，占位文字为「爱发电订单号」，一个「验证」按钮，以及一个「购买赞助版」链接（`Sponsor.OpenSponsorPage`）。
- 粘贴时自动去掉空白。按回车等同于点「验证」。

| 状态 | 表现 |
| --- | --- |
| 空闲 | 输入框和按钮可用，没有提示 |
| 本地格式不对 | 不联网，直接提示「订单号应为一串数字，请从爱发电『我的订单』里复制。」 |
| 验证中 | 按钮和输入框禁用，显示不定进度条和「正在验证…」。关掉窗口时取消请求 |
| 成功 | 写入凭证，卡片收起，立即初始化并播放感谢特效，提示「验证成功，感谢你的赞助！」。导航栏和托盘的「支持作者」随 `Sponsor.Changed` 隐藏 |
| `NotFound` | 「没有找到这个订单。请确认复制的是格律赞助版的订单号。」 |
| `WrongProduct` | 「这个订单不是格律赞助版。」 |
| `NotPaid` | 「这个订单还没有付款成功，付款完成后再试。」 |
| `RateLimited` | 「尝试次数太多，请过几分钟再试。」 |
| `UpstreamUnavailable` | 「暂时查不到爱发电的订单，请稍后再试。」 |
| `NetworkError` | 「连不上验证服务，请检查网络后重试。」 |
| `ServerError`、`BadResponse` | 「验证服务出错了，请稍后再试。一直这样的话，请反馈给作者。」 |

- 英文对应写进 `L.Sponsor.cs`，例如 "Bought the supporter edition?"、"Afdian order number"、"Verify"、"Couldn't reach the verification service. Check your network and try again."，与现有徽章的 "Supporter edition" 用词一致。
- 失败提示用 `Hint` 样式。`NetworkError` 和 `UpstreamUnavailable` 提示用户重试，其余提示用户检查订单号。
- `InitSponsorThanks` 会挂接事件，所以只能调用一次，用一个字段记下是否已初始化。成功时「关于」页正显示着，就紧接着 `PlayThanks()`。
- 商店版的「由 Microsoft Store 自动更新」卡片仍只在 `StoreEdition.IsStore` 时显示。解锁后的免费版照常用 `Updater` 更新。

### 「支持作者」入口

- 设置窗口导航栏底部的按钮、托盘菜单的「支持作者（赞助版）…」，按 v1.21.0 原样恢复，只在 `!Sponsor.IsActive` 时显示。
- 两处入口都调用 `Sponsor.OpenSponsorPage()`，打开官网 `#sponsor`，不直接链到爱发电。
- 提示文字改写：「赞助版和免费版是同一个程序，功能完全一样。喜欢格律的话，可以在爱发电购买赞助版支持作者，再用订单号在『关于』页解锁专属的感谢特效。」英文对应写进 `L.Sponsor.cs`。

### 文档同步

- `docs/dev/architecture.md`：「商店版（赞助版）」一节改为「赞助版」，补上爱发电解锁、凭证格式和验证服务。
- `docs/dev/setup-and-release.md`：加「赞助版验证服务」一节，写明部署和换钥步骤。
- `docs/TODO.md`：更新「赞助版改在爱发电上架」一条。
- `docs/CHANGELOG.md`：发版时写。
- 打包前 `tools/Check-I18n.ps1` 要能通过。

## 5. 官网

- 恢复首屏的「赞助版 ¥18」按钮（`href="#sponsor"`），以及下载区的赞助版卡片和对比表。样式和 `sponsor.mp4` 都还在，结构参考 `ad2f66b` 的 `site/index.html`，中英两版（`site/index.html`、`site/en/index.html`）都要改。
	- 卡片按钮链到电铺商品页（`ifdian.net` 域名，商品网址等 Max 建好后提供），替换原来的商店徽章。
	- 文案改为「在爱发电购买，用订单号在程序『关于』页解锁」，去掉「商店一键安装、自动更新」「商店签名」这两条。
	- 对比表的「更新」「从哪里装」「安全提示」两版相同，改为只保留有差异的行。
- 隐私政策（`site/privacy/`、`site/en/privacy/`）：
	- 适用范围改成：免费版，以及通过爱发电订单号解锁的赞助版。保留商店版的历史说明。
	- 「格律什么时候联网」加一条：只有在「关于」页点「验证」时，程序才会把输入的订单号发到作者部署在阿里云函数计算（中国香港）的验证服务。服务会收到订单号、IP 地址和程序版本号，用订单号向爱发电查询订单，不保存到数据库。
	- 日志只记订单号尾 4 位和不可逆的标记，保存 30 天。验证成功后，凭证只存在本机数据目录，之后不再联网。
	- 「爱发电」按它自己的隐私政策处理付款信息。
- 卡片和首屏按钮等商品公开时再上线。隐私政策描述的是程序的联网行为，建议随程序发版一起上线（见待定问题 5）。
- README 目前没有赞助信息，本需求不改。

## 6. 上线顺序

1. **程序发版**：带解锁功能和「支持作者」入口。按项目流程，先在 `test` 验收，再从 `main` 发布。
2. **Max 公开电铺商品**。
3. **上线官网卡片**。

- 第 1 步到第 3 步之间，「支持作者」打开的官网没有赞助卡片，只能停在首页。程序里也已经有「已购买赞助版？」卡片，却还没有地方能买。
- 建议三步在同一天完成：发版并确认自动更新清单生效后，Max 立即公开商品，接着推送官网。官网分支提前在本需求里准备好，Max 公开商品后再合并推送。
- 验证服务要在第 1 步之前部署好并通过端到端测试。

## 7. 需要 Max 做的事和提供的信息

| 步骤 | 谁做 | 说明 |
| --- | --- | --- |
| 确认本方案和待定问题 | Max | 回复后开始开发 |
| 在电铺建「格律 赞助版」商品，先不公开 | Max | 一次性 ¥18，只用一个规格。查一下商品隐藏时能否凭链接购买（端到端测试要用），以及能否给电铺商品生成兑换码（待定问题 1） |
| 提供商品 ID 和商品页网址 | Max → 开发会话 | 商品 ID 填进 `AfdianPlanId`，也可以从测试订单的 `plan_id` 读出。网址供官网使用 |
| 取得 `user_id` 和 token | Max | 在开发者后台 `https://afdian.com/dashboard/dev` 取得，只填进函数的环境变量，**不要发给 agent** |
| 运行 `tools/New-SponsorKey.ps1` | Max | 私钥留在本机并离线备份。终端打印的 `k1`、`k2` 公钥发给开发会话 |
| 决定域名（待定问题 4） | Max | 用自定义域名的话，在 DNS 加 CNAME，并准备证书 |
| 开通函数计算并部署 | Max | 按第 2 节「部署」操作。zip 由开发会话打包 |
| 用公开地址自测 | 开发会话 | 不需要凭据 |
| 准备一笔真实订单 | Max | 见第 8 节 |
| 发版、公开商品、上线官网 | Max 授权，管家会话执行 | 按第 6 节 |

## 8. 测试

### 离线自动测试

**服务端**（`node --test server/sponsor-unlock/test`），用模拟的 `fetch` 返回爱发电响应，测试用的密钥对在测试里临时生成：

- 签名：用文档的测试向量复算 `a4acc28b81598b7e5d84ebdc3e91710c`。另造一组含 `out_trade_no` 的参数，核对签名的拼接顺序。
- 判定：
	- 正常订单：签出的凭证用公钥验得过。
	- `plan_id` 不符、`product_type` 为 0、`status` 不是 2、金额低于下限：分别返回 `wrong_product`、`wrong_product`、`not_paid`、`wrong_product`。
	- 列表为空、列表里只有订单号不同的订单：返回 `not_found`。
	- 兑换码订单：`AllowRedeem` 关时拒绝，开时接受。
- 爱发电出错：
	- `ec` 为 400004、400005：返回 `upstream_unavailable`，并且不换域名。
	- `ifdian.net` 连接失败、超时、返回 503：改用 `afdian.com`，换过去后成功。
	- 两个域名都失败：返回 `upstream_unavailable`。
	- 返回的不是 JSON：返回 `upstream_unavailable`。
- 请求：
	- 不是 POST：405。其他路径：404。
	- 请求体超过 1 KB、不是 JSON、订单号含字母或位数不对：400，并且不调用 `fetch`。
- 限流：同一 IP 第 6 次请求返回 429，换 IP 不受影响，时间推过一分钟后恢复。
- 配置：缺少任一必需的环境变量时返回 500，日志不打印变量值。
- 日志：截获所有输出，断言里面没有完整订单号、token、私钥和爱发电返回的原文。

**客户端**（`tests/SponsorUnlock/`，沿用 `tests/ClickRaise` 的 `Harness.targets` 方式，只编入测试入口，不接管桌面）：

- 验签：
	- 合法凭证通过。
	- 篡改 `order`、`issuedAt`、`signature` 中任意一位都不通过。
	- `keyId` 未知或已停用（即「过期」）不通过。`format` 为 2 不通过。
	- 缺少字段、JSON 损坏、签名不是 64 字节都不通过。
	- 跨语言夹具：用测试密钥（只用于测试，提交进 `tests/SponsorUnlock/fixtures/`）由 Node 签名，C# 验签，确认两端的签名格式一致。
- 网络（注入假的 `HttpMessageHandler`）：
	- 每个错误代码都映射到对应的枚举值。
	- 超时、DNS 失败、连接被拒都算 `NetworkError`。
	- 返回 200 但不是 JSON，或超过 16 KB：`BadResponse`。
	- 返回的凭证签名不对，或订单号与输入不一致：`BadResponse`，不保存。
	- 成功：保存文件，`Sponsor.IsActive` 变成 true，并触发 `Changed`。
- 存储：
	- 保存后读回结果一致。
	- 文件损坏或签名不对时视为未解锁，文件保留不删。
	- 恢复配置备份不影响凭证。
	- `--data` 指定的目录互相隔离。
- 界面：在测试入口里离屏创建设置窗口，切换各个状态，检查控件的可见性和启用状态，截图存进 `artifacts/sponsor-unlock/`，中英文各一套。
- `tools/Check-I18n.ps1` 通过，`dotnet build` 没有新增警告。

### 需要 Max 配合的端到端测试

1. 部署完成后，开发会话用公开地址发不存在的订单号，期望 `not_found`。再发格式错误的订单号，期望 `invalid_order`。
2. 准备一笔真实订单。创作者通常不能购买自己的商品，所以要用另一个爱发电账号，或者请亲友代买。买之前先确认商品隐藏时能否凭链接购买，不能的话要临时公开。拿到订单号后发给开发会话。
3. 开发会话核对：这笔订单返回的 `plan_id`、`product_type`、`status`、`total_amount` 和订单号长度都符合预期，再据此收紧订单号格式。
4. 实机验证：先退出正式实例，再在 Max 的电脑上运行开发测试包的 `--data` 测试实例，在「关于」页输入订单号。
	- 看到成功提示和感谢特效。「支持作者」从导航栏和托盘消失。
	- 重启后仍是赞助版。断网后重启，仍是赞助版。
	- 把 `sponsor-license.json` 拷到另一台电脑的数据目录，或在另一台电脑再输一次同一个订单号，都能解锁（不限设备）。
	- 输入一笔按月发电或自选金额的订单号（有的话），提示「不是格律赞助版」。
5. （可选）在爱发电后台给测试订单退款，然后在新的数据目录里再验证一次，看查单结果怎么变，作为待定问题 2 的依据。
6. 在函数计算控制台看日志：每条只有尾 4 位和标记。记下冷启动和查单耗时。

## 9. 待定问题（请 Max 拍板）

1. **买过商店版的 3 位用户怎么拿到赞助身份。** 他们没有爱发电订单号。商店版已停止维护，换回免费版才能继续收到更新。Partner Center 也不提供买家联系方式，需要在 B 站或官网 FAQ 发通知，请他们凭商店的购买记录联系 Max。可选做法：
	- A. Max 给他们发爱发电兑换码（要先确认电铺商品能否生成兑换码）。兑换后的订单 `total_amount` 为 0.00，带 `redeem_id`，服务端打开 `AllowRedeem` 就能认。流程和普通买家完全相同，程序不用另外处理。
	- B. 服务端支持手动码：Max 生成 3 个随机码，把它们的哈希放进环境变量，私信发给用户。用户在同一个输入框里输入手动码，服务端签发 `order` 为 `manual-…` 的凭证。不依赖爱发电，但要多写一条分支，订单号格式也要放宽。
	- C. 不专门处理：他们继续用商店版（停在 1.21.x），或者自己在爱发电再买一次。
2. **退款后凭证还认不认。** 文档只定义了 `status == 2` 是交易成功，没有说明退款后的状态。新的验证每次都会实时查单，所以退款后的订单很可能验证不过（以第 8 节第 5 步的实测为准）。已经发到用户本机的凭证离线有效，撤不回来。可选做法：
	- A. 已签发的凭证照认。只按查单结果拦住新的验证。
	- B. 发版时在程序里内置停用名单，存订单号的哈希，只对升级后的客户端生效。
	- C. 定期联网复查：违背「离线也认」，还多了一个依赖，不推荐。
3. **订单号被分享出去怎么办。** Max 已接受不限次数。可选做法：
	- A. 不处理。
	- B. 日志里的订单标记可以统计每笔订单被验证了多少次。发现某个订单被大量使用时，把它的标记加进服务端的停用名单环境变量，只拦新的激活，已解锁的不受影响。
	- C. 在 B 的基础上，再按 2B 在程序里停用。
	- 方案默认按 A 实现，但先把订单标记记进日志，以后要做 B 时不用改代码结构。
4. **域名。** 推荐绑定自定义域名，例如 `api.<域名>`：
	- 默认域名官方标注仅用于测试，而且地址一旦写进客户端就很难再换。
	- 中国香港地域不用备案，要的是一个域名和一张证书。证书到期前要续期。
	- 如果 Max 没有自己的域名，可以先用默认域名上线。代价是哪天平台限制了默认域名，就要发新版换地址。在那之前已解锁的用户不受影响。
5. **隐私政策什么时候上线。** 推荐随程序发版（第 6 节第 1 步）一起上线，因为程序从那一版起有了新的联网行为。赞助卡片仍按原定等商品公开后再上线。
6. **以下各项先按推荐写，Max 可以改**：
	- 最低金额 18.00 元，写在环境变量里，可以改。
	- 不开最小实例（开的话每月约 5 元，可以免去冷启动）。
	- 实例上限 2 个。
	- 每个 IP 每分钟 5 次、每小时 30 次。
	- 日志保存 30 天。

## 参考资料

本次读取日期均为 2026-12-21。

- 爱发电开发者文档：<https://afdian.com/p/9c65d9cc617011ed81c352540025c377>（正文经 `https://ifdian.net/api/post/get-detail?post_id=9c65d9cc617011ed81c352540025c377` 读取）
- 函数计算：
	- [HTTP 触发器使用限制和调用方式](https://help.aliyun.com/zh/functioncompute/fc-3-0/user-guide/http-triggers-overview)
	- [禁止默认域名跳转到站外](https://help.aliyun.com/zh/functioncompute/fc-3-0/product-overview/forbidden-to-use-the-default-public-network-domain-name-of-function-compute-to-redirect-to-the-outside-of-the-station)
	- [配置自定义域名](https://help.aliyun.com/zh/functioncompute/fc-3-0/user-guide/configure-custom-domain-names)
	- [运行时列表](https://help.aliyun.com/zh/functioncompute/fc-3-0/user-guide/runtime-overview-3)
	- [实例数上限](https://help.aliyun.com/zh/functioncompute/fc/user-guide/overview-of-configuring-the-maximum-number-of-on-demand-instances)
	- [环境变量](https://help.aliyun.com/zh/functioncompute/fc-3-0/user-guide/environment-variables-1)
	- [日志功能](https://help.aliyun.com/zh/functioncompute/fc-3-0/user-guide/configure-the-logging-feature)
	- [计费概述](https://help.aliyun.com/zh/functioncompute/billing-overview-of-fc)
	- [按量付费](https://help.aliyun.com/zh/functioncompute/pay-as-you-go-billing-methods)
	- [试用额度](https://help.aliyun.com/zh/functioncompute/trial-quota-1)
