/*
 * 官网脚本：顶栏、页脚、语言切换、版本信息、更新日志、致谢、演示视频按需播放。
 * 全部是原生 JS，不依赖任何库。
 * 更新日志、致谢、最新版本信息由 Build-Site.ps1 在组装网站时放进 data/ 目录，这里只读同一个网站里的文件，不访问 GitHub。
 */
"use strict";

/*
 * 下载地址来自本次发行版，站点配置只放固定链接。
 */
const SITE = {
	repo: "https://github.com/mizepeng/partita",
	bilibili: "https://space.bilibili.com/40760541",
	// 首页「看完整介绍视频」的链接：B 站上的 MyDesktop 介绍视频
	introVideo: "https://www.bilibili.com/video/BV1SppP6pEUB/",
	// 两个版本都能下载时推荐哪一版：classic 是经典版，rust 是 Rust 版。推荐标记、卡片和更新日志的先后、首页最上面的下载按钮都跟着它，只改这一处
	recommended: "classic",
};

/*
 * 页面语言看 <html lang>：中文页面在网站根目录，英文页面在 en/ 下，和中文页面一一对应。
 * 脚本里的界面文字用 T(中文, 英文) 同时写，和程序的 Core/L*.cs 一样；英文用词以程序的英文界面为准（分区 = zone）。
 */
const LANG = { "zh-CN": "zh", "en": "en" }[document.documentElement.lang];
if (!LANG) {
	throw new Error(`页面的 lang 只能是 zh-CN 或 en，实际是「${document.documentElement.lang}」`);
}

function T(zh, en) {
	return LANG === "en" ? en : zh;
}

// 网站根目录（素材、data/ 都在这里），英文页面也指向根目录
const ROOT = document.body.dataset.root || "./";

// 当前语言的首页
const HOME = ROOT + T("", "en/");

// 各页面在语言目录下的路径，切换语言时跳到另一种语言的同一页
const PAGES = {
	home: "",
	changelog: "changelog/",
	faq: "faq/",
	thanks: "thanks/",
	privacy: "privacy/",
};

const PAGE = document.body.dataset.page || "home";
if (!(PAGE in PAGES)) {
	throw new Error(`未知的 data-page：${PAGE}`);
}

const PRODUCT = T("格律", "Partita");

const ICONS = {
	github: '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8z"/></svg>',
	bilibili: '<svg viewBox="0 0 24 24" aria-hidden="true"><path fill-rule="evenodd" d="M6.9 2.3a1 1 0 0 1 1.4 0L10.8 4.8h2.4l2.5-2.5a1 1 0 1 1 1.4 1.4l-1.1 1.1H19a3 3 0 0 1 3 3v9.4a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V7.8a3 3 0 0 1 3-3h3l-1.1-1.1a1 1 0 0 1 0-1.4zM5 6.8a1 1 0 0 0-1 1v9.4a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1V7.8a1 1 0 0 0-1-1H5zm2.6 4.3a1 1 0 0 1 1.2-.7l2 .6a1 1 0 0 1-.6 1.9l-2-.6a1 1 0 0 1-.6-1.2zm8.8 0a1 1 0 0 0-1.2-.7l-2 .6a1 1 0 0 0 .6 1.9l2-.6a1 1 0 0 0 .6-1.2zM9 14.6c.6.6 1.6 1 3 1s2.4-.4 3-1"/></svg>',
	menu: '<svg viewBox="0 0 24 24" fill="none" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16"/></svg>',
};

function escapeHtml(text) {
	return text.replace(/[&<>"']/g, ch => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[ch]);
}

/*
 * 行内 Markdown：只处理仓库文档里用到的几种写法（加粗、行内代码、链接），先转义再替换，不会把文档内容当作 HTML 执行。
 */
function inlineMarkdown(text) {
	let html = escapeHtml(text);
	html = html.replace(/`([^`]+)`/g, "<code>$1</code>");
	html = html.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
	html = html.replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, '<a href="$2">$1</a>');
	return html;
}

async function fetchData(name) {
	const response = await fetch(ROOT + "data/" + name, { cache: "no-cache" });
	if (!response.ok) {
		throw new Error(`data/${name}: HTTP ${response.status}`);
	}
	return response;
}

/*
 * 读取失败时在原处显示错误。what 是 [中文, 英文] 两种说法，整句按语言各写各的。
 */
function showLoadError(container, what, err) {
	console.error(err);
	const message = escapeHtml(err.message);
	container.innerHTML = `<div class="load-error">${T(
		`${what[0]}加载失败（${message}），可以到 <a href="${SITE.repo}">GitHub</a> 查看。`,
		`Couldn't load the ${what[1]} (${message}). You can view it on <a href="${SITE.repo}">GitHub</a>.`)}</div>`;
}

/* ---------- 顶栏与页脚 ---------- */

function brandHtml() {
	return `<a class="brand" href="${HOME}"><img src="${ROOT}assets/img/app.png" alt="" width="30" height="30"><span>${PRODUCT}</span>${T("<small>桌面分区</small>", "")}</a>`;
}

/*
 * 另一种语言的同一页；带上当前的 #锚点（功能、下载、更新日志的版本号两边一样）。
 */
function otherLanguageUrl(lang) {
	return ROOT + (lang === "en" ? "en/" : "") + PAGES[PAGE] + location.hash;
}

function renderHeader() {
	const header = document.querySelector(".site-header");
	if (!header) {
		return;
	}
	const current = name => (name === PAGE ? ' aria-current="page"' : "");
	// 两种语言的名字都写原文，看不懂当前语言的人也认得出自己的语言
	const langLink = (lang, label, htmlLang) => `<a href="${otherLanguageUrl(lang)}" lang="${htmlLang}" hreflang="${htmlLang}" data-lang="${lang}"${lang === LANG ? ' aria-current="true"' : ""}>${label}</a>`;
	header.innerHTML = `
		<div class="wrap">
			${brandHtml()}
			<button class="nav-toggle" type="button" aria-label="${T("打开菜单", "Open menu")}" aria-expanded="false">${ICONS.menu}</button>
			<nav class="nav" aria-label="${T("主菜单", "Main menu")}">
				<a href="${HOME}#features">${T("功能", "Features")}</a>
				<a href="${HOME}#download">${T("下载", "Download")}</a>
				<a href="${HOME}changelog/"${current("changelog")}>${T("更新日志", "Changelog")}</a>
				<a href="${HOME}faq/"${current("faq")}>${T("常见问题", "FAQ")}</a>
				<a href="${HOME}thanks/"${current("thanks")}>${T("致谢", "Credits")}</a>
				<span class="lang-switch" role="group" aria-label="${T("语言", "Language")}">${langLink("zh", "中文", "zh-CN")}${langLink("en", "English", "en")}</span>
				<span class="icon-row">
					<a class="icon-link" href="${SITE.bilibili}" title="${T("B 站：麦格马戈登", "Bilibili: 麦格马戈登")}" aria-label="${T("B 站", "Bilibili")}">${ICONS.bilibili}</a>
					<a class="icon-link" href="${SITE.repo}" title="GitHub" aria-label="GitHub">${ICONS.github}</a>
				</span>
			</nav>
		</div>`;
	header.querySelectorAll(".lang-switch a").forEach(a => {
		a.addEventListener("click", event => {
			if (a.dataset.lang === LANG) {
				event.preventDefault();
				return;
			}
			// 点的时候再取锚点，页面里跳转过的位置也带过去
			a.href = otherLanguageUrl(a.dataset.lang);
			markLanguageHintDone();
		});
	});
	const toggle = header.querySelector(".nav-toggle");
	const nav = header.querySelector(".nav");
	toggle.addEventListener("click", () => {
		const open = nav.classList.toggle("open");
		toggle.setAttribute("aria-expanded", String(open));
	});
	nav.addEventListener("click", event => {
		if (event.target.closest("a")) {
			nav.classList.remove("open");
			toggle.setAttribute("aria-expanded", "false");
		}
	});
}

function renderFooter() {
	const footer = document.querySelector(".site-footer");
	if (!footer) {
		return;
	}
	const year = new Date().getFullYear();
	footer.innerHTML = `
		<div class="wrap">
			<div class="footer-grid">
				<div>
					${brandHtml()}
					<p style="margin:12px 0 0;max-width:340px">${T("让 Windows 11 桌面井井有条。", "A tidy desktop for Windows 11.")}</p>
				</div>
				<div class="footer-links">
					<div>
						<h4>${T("产品", "Product")}</h4>
						<a href="${HOME}#features">${T("功能", "Features")}</a>
						<a href="${HOME}#download">${T("下载", "Download")}</a>
						<a href="${HOME}changelog/">${T("更新日志", "Changelog")}</a>
					</div>
					<div>
						<h4>${T("帮助", "Help")}</h4>
						<a href="${HOME}faq/">${T("常见问题", "FAQ")}</a>
						<a href="${SITE.repo}/issues/new/choose">${T("反馈问题", "Report a problem")}</a>
						<a href="${HOME}privacy/">${T("隐私策略", "Privacy policy")}</a>
					</div>
					<div>
						<h4>${T("关注", "Follow")}</h4>
						<a href="${SITE.bilibili}">${T("B 站：麦格马戈登", "Bilibili: 麦格马戈登")}</a>
						<a href="${SITE.repo}">GitHub</a>
						<a href="${HOME}thanks/">${T("致谢", "Credits")}</a>
					</div>
				</div>
			</div>
			<p class="footer-note">${T(
				`© ${year} 格律。源代码公开只为方便查看，不是开源项目，未经许可不得复制、修改或再分发。<br>页面中的演示画面基于项目的界面演示素材制作，文件名与布局均为示例。`,
				`© ${year} Partita. The source code is public for reference only. Partita isn't open source, and its code may not be copied, modified or redistributed without permission.<br>The demos on this site are made from the project's UI demo assets, and the file names and layouts are examples.`)}</p>
		</div>`;
}

/* ---------- 最新版本 ---------- */

function formatDate(iso) {
	// 按北京时间取日期，和更新日志里的日期一致
	return new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Shanghai", year: "numeric", month: "2-digit", day: "2-digit" }).format(new Date(iso));
}

function formatSize(bytes) {
	return (bytes / 1024 / 1024).toFixed(1) + " MB";
}

let releasePromise = null;

function loadRelease() {
	if (!releasePromise) {
		releasePromise = fetchData("release.json").then(r => r.json());
	}
	return releasePromise;
}

/*
 * 经典版和 Rust 版。release.json 最外层是经典版，rust 是 Rust 版，还没有发布时没有 rust，页面里也没有它的内容（见 Build-Site.ps1）。
 * log 是更新日志的文件名，没有时不显示这一版的日志。
 */
const EDITIONS = {
	classic: {
		name: T("经典版", "Classic"),
		info: release => release,
		log: () => "CHANGELOG.md",
	},
	rust: {
		name: T("Rust 版", "Rust version"),
		info: release => release.rust,
		log: release => release.rust?.changelog,
	},
};

if (!(SITE.recommended in EDITIONS)) {
	throw new Error(`未知的 recommended：${SITE.recommended}`);
}

/*
 * 推荐的排在前面。Rust 版还没有发布，或者暂停提供时，推荐经典版。
 */
function editionOrder(release) {
	const rustFirst = SITE.recommended === "rust" && release.rust && !release.rust.paused;
	return rustFirst ? ["rust", "classic"] : ["classic", "rust"];
}

/*
 * 打开带锚点的网址（程序里的「支持作者」会打开 #sponsor）时，浏览器按当时的布局平滑滚动过去。
 * 版本信息在滚动途中读到的话，下载卡片会变高，窄屏时排在它下面的赞助版卡片跟着下移，滚动就停偏了。
 * 所以布局变化后再对准一次锚点；用户已经自己滚动过就不动。
 */
let userScrolled = false;
for (const type of ["wheel", "touchmove", "keydown"]) {
	window.addEventListener(type, () => {
		userScrolled = true;
	}, { once: true, passive: true });
}

function realignAnchor() {
	if (location.hash && !userScrolled) {
		document.getElementById(location.hash.slice(1))?.scrollIntoView();
	}
}

async function applyRelease() {
	const targets = document.querySelectorAll("[data-rel]");
	if (targets.length === 0) {
		return;
	}
	let release;
	try {
		release = await loadRelease();
	}
	catch (err) {
		console.error(err);
		// 下载按钮的默认地址是 GitHub 发行版页面，读不到版本信息时照样能下载；这里只把出错写在版本信息的位置上
		document.querySelectorAll("[data-rel-error]").forEach(el => {
			el.hidden = false;
			el.textContent = T("版本信息加载失败，点下载会打开 GitHub 发行版页面。", "Couldn't load the version info. Download opens the GitHub releases page.");
		});
		return;
	}
	const best = editionOrder(release)[0];
	// 写在某一版卡片里的用那一版的信息，其余的用推荐的那一版。页面和版本信息不是同一次部署的，可能还没有这一版，就留着默认的链接
	const infoOf = el => EDITIONS[el.closest("[data-edition]")?.dataset.edition ?? best].info(release);
	targets.forEach(el => {
		const key = el.dataset.rel;
		if (key === "edition") {
			el.textContent = EDITIONS[best].name;
			return;
		}
		const info = infoOf(el);
		if (!info) {
			return;
		}
		switch (key) {
			case "version":
				el.textContent = "v" + info.version;
				break;
			case "date":
				el.textContent = formatDate(info.publishedAt);
				break;
			case "size":
				el.textContent = formatSize(info.installer.size);
				break;
			case "download":
				el.href = info.installer.mirror || info.installer.url;
				break;
			case "notes":
				el.href = info.url;
				break;
			default:
				throw new Error(`未知的 data-rel：${key}`);
		}
	});
	document.querySelectorAll("[data-package]").forEach(row => {
		const item = infoOf(row)?.[row.dataset.package];
		if (!item) {
			return;
		}
		const primary = row.querySelector("[data-primary]");
		const source = item.mirror ? T("国内下载", "China mirror") : "GitHub";
		primary.href = item.mirror || item.url;
		primary.setAttribute("aria-label", source + " · " + item.name);
		row.querySelector("[data-source]").textContent = source;
		const backup = row.querySelector("[data-backup]");
		backup.href = item.url;
		backup.setAttribute("aria-label", backup.textContent + " · " + item.name);
		backup.hidden = !item.mirror;
		row.querySelector("[data-size]").textContent = formatSize(item.size);
		row.querySelector("[data-filename]").textContent = item.name;
		row.querySelector("[data-sha]").textContent = item.sha256;
		row.hidden = false;
	});
	document.querySelectorAll(".edition[data-edition]").forEach(card => {
		const first = card.dataset.edition === best;
		const badge = card.querySelector("[data-recommended]");
		if (badge) {
			badge.hidden = !first;
		}
		// 只有推荐的那一版用实心按钮
		if (!first) {
			card.querySelectorAll(".btn-primary").forEach(button => button.classList.replace("btn-primary", "btn-ghost"));
		}
		if (first) {
			card.parentElement.prepend(card);
		}
	});
	document.querySelectorAll("[data-rel-ready]").forEach(el => {
		el.hidden = !infoOf(el);
	});
	realignAnchor();
}

function applyConfigLinks() {
	const links = {
		intro: SITE.introVideo,
	};
	document.querySelectorAll("[data-cfg]").forEach(el => {
		const url = links[el.dataset.cfg];
		if (url === undefined) {
			throw new Error(`未知的 data-cfg：${el.dataset.cfg}`);
		}
		if (url) {
			el.href = url;
			el.hidden = false;
		}
	});
}

/* ---------- 更新日志 ---------- */

function compareVersion(a, b) {
	const pa = a.split(".").map(Number);
	const pb = b.split(".").map(Number);
	for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
		const diff = (pa[i] || 0) - (pb[i] || 0);
		if (diff !== 0) {
			return diff;
		}
	}
	return 0;
}

const KINDS = {
	"新增": "add",
	"改进": "improve",
	"修复": "fix",
};

const KIND_LABELS = {
	add: T("新增", "New"),
	improve: T("改进", "Improved"),
	fix: T("修复", "Fixed"),
};

// 更新日志和致谢名单只有中文，英文页面上给这些内容标上中文，读屏和字体按中文处理
const ZH_CONTENT = T("", ' lang="zh-CN"');

/*
 * 解析 docs/CHANGELOG.md：「## 版本（日期）」开始一个版本，「- 新增：…」这样的行是一条改动，其余文字作为说明段落。
 * 认不出的标题格式直接报错，免得哪天改了格式、网站悄悄少了版本。
 */
function parseChangelog(markdown) {
	const releases = [];
	let current = null;
	for (const raw of markdown.split("\n")) {
		const line = raw.trimEnd();
		if (line === "" || line.startsWith("# ")) {
			continue;
		}
		if (line.startsWith("## ")) {
			const match = line.match(/^## (\d+\.\d+\.\d+)（(\d{4}-\d{2}-\d{2})）$/);
			if (!match) {
				throw new Error(`更新日志里认不出的版本标题：${line}`);
			}
			current = { version: match[1], date: match[2], notes: [], items: [] };
			releases.push(current);
			continue;
		}
		if (!current) {
			throw new Error(`更新日志在第一个版本标题之前有内容：${line}`);
		}
		if (line.startsWith("- ")) {
			const body = line.slice(2);
			const kindMatch = body.match(/^(新增|改进|修复)：(.*)$/);
			if (kindMatch) {
				current.items.push({ kind: KINDS[kindMatch[1]], text: kindMatch[2] });
			}
			else {
				current.items.push({ kind: "other", text: body });
			}
			continue;
		}
		current.notes.push(line);
	}
	return releases;
}

/*
 * 更新日志里每一版的标记：召回的先写出来，它就算最新也不再推荐下载。
 */
function releaseBadge(version, info, isLatest) {
	if (info.recalled?.includes(version)) {
		return `<span class="badge badge-paused">${T("已召回", "Recalled")}</span>`;
	}
	return isLatest ? `<span class="badge badge-free">${T("最新版本", "Latest")}</span>` : "";
}

function renderRelease(release, badge) {
	const items = release.items.map(item => {
		const label = item.kind in KIND_LABELS ? `<span class="kind kind-${item.kind}">${KIND_LABELS[item.kind]}</span>` : '<span class="kind kind-other">·</span>';
		return `<li data-kind="${item.kind}">${label}<span${ZH_CONTENT}>${inlineMarkdown(item.text)}</span></li>`;
	}).join("");
	const notes = release.notes.map(n => `<p${ZH_CONTENT} style="margin:0 0 12px;color:var(--text-2)">${inlineMarkdown(n)}</p>`).join("");
	return `
		<article class="release" id="v${release.version}">
			<div class="release-head">
				<h2>${release.version}</h2>
				<time datetime="${release.date}">${release.date}</time>
				${badge}
			</div>
			<div>${notes}<ul class="changes">${items}</ul></div>
		</article>`;
}

async function loadReleasedChangelog(edition) {
	const release = await loadRelease();
	const markdown = await fetchData(EDITIONS[edition].log(release)).then(r => r.text());
	// 只显示已经发了 Release 的版本：发版时先提交更新日志、几分钟后才建 Release，这段时间里不显示下载不到的新版本
	const { version } = EDITIONS[edition].info(release);
	return parseChangelog(markdown).filter(r => compareVersion(r.version, version) <= 0);
}

/*
 * 网址里的锚点指着哪一版：#rust、#classic，或者 #v2.0.0 这样的版本号，主版本号是 1 的是经典版。都不是时用推荐的那一版。
 */
function editionFromHash(release) {
	const name = location.hash.slice(1);
	if (name in EDITIONS) {
		return name;
	}
	const major = name.match(/^v(\d+)\./)?.[1];
	if (!major) {
		return editionOrder(release)[0];
	}
	return major === "1" ? "classic" : "rust";
}

async function initChangelogPage() {
	const container = document.getElementById("changelog");
	if (!container) {
		return;
	}
	let shown = "";
	const show = async () => {
		try {
			const release = await loadRelease();
			const editions = editionOrder(release).filter(e => EDITIONS[e].log(release));
			const wanted = editionFromHash(release);
			const edition = editions.includes(wanted) ? wanted : editions[0];
			if (edition === shown) {
				return;
			}
			shown = edition;
			const releases = await loadReleasedChangelog(edition);
			// 读的时候又点了另一版，留给后来的那次
			if (edition === shown) {
				renderChangelog(container, editions, edition, EDITIONS[edition].info(release), releases);
			}
		}
		catch (err) {
			shown = "";
			showLoadError(container, ["更新日志", "changelog"], err);
		}
	};
	window.addEventListener("hashchange", show);
	await show();
}

function renderChangelog(container, editions, edition, info, releases) {
	const counts = { add: 0, improve: 0, fix: 0 };
	releases.forEach(r => r.items.forEach(i => {
		if (i.kind in counts) {
			counts[i.kind]++;
		}
	}));
	// 只有一版时不显示切换
	const tabs = editions.length < 2 ? "" : `
		<nav class="edition-tabs" aria-label="${T("选择版本", "Choose a version")}">
			${editions.map(e => `<a href="#${e}"${e === edition ? ' aria-current="true"' : ""}>${EDITIONS[e].name}</a>`).join("")}
		</nav>`;
	const total = releases.length;
	// 换一版时整块重画，用键盘选的焦点要留在切换上
	const focused = container.querySelector(".edition-tabs")?.contains(document.activeElement);
	container.innerHTML = `${tabs}
		<div class="filters" role="group" aria-label="${T("按类型筛选", "Filter by type")}">
			<button class="chip" type="button" data-filter="all" aria-pressed="true">${T(`全部 · ${total} 个版本`, `All · ${total} ${total === 1 ? "version" : "versions"}`)}</button>
			<button class="chip" type="button" data-filter="add" aria-pressed="false">${KIND_LABELS.add} ${counts.add}</button>
			<button class="chip" type="button" data-filter="improve" aria-pressed="false">${KIND_LABELS.improve} ${counts.improve}</button>
			<button class="chip" type="button" data-filter="fix" aria-pressed="false">${KIND_LABELS.fix} ${counts.fix}</button>
		</div>
		${releases.map((r, i) => renderRelease(r, releaseBadge(r.version, info, i === 0))).join("")}`;
	if (focused) {
		container.querySelector(".edition-tabs [aria-current]").focus();
	}
	openExternalInNewTab(container);
	container.querySelectorAll(".chip").forEach(chip => {
		chip.addEventListener("click", () => {
			const filter = chip.dataset.filter;
			container.querySelectorAll(".chip").forEach(c => c.setAttribute("aria-pressed", String(c === chip)));
			container.querySelectorAll(".release").forEach(article => {
				let visible = 0;
				article.querySelectorAll(".changes li").forEach(li => {
					const show = filter === "all" || li.dataset.kind === filter;
					li.hidden = !show;
					visible += show ? 1 : 0;
				});
				article.hidden = visible === 0;
			});
		});
	});
	if (location.hash) {
		document.getElementById(location.hash.slice(1))?.scrollIntoView();
	}
}

/*
 * 首页的「最近更新」，两版都发布以后各显示最新的一版。暂停提供的不显示。
 */
async function initLatestChanges() {
	const container = document.getElementById("latest-changes");
	if (!container) {
		return;
	}
	try {
		const release = await loadRelease();
		const editions = editionOrder(release).filter(e => EDITIONS[e].log(release) && !EDITIONS[e].info(release).paused);
		const latest = await Promise.all(editions.map(async e => (await loadReleasedChangelog(e))[0]));
		container.innerHTML = latest.map((one, i) => {
			const badge = release.rust ? `<span class="badge badge-free">${EDITIONS[editions[i]].name}</span>` : releaseBadge(one.version, release, true);
			return renderRelease(one, badge);
		}).join("");
	}
	catch (err) {
		showLoadError(container, ["最近更新", "latest changes"], err);
		return;
	}
	openExternalInNewTab(container);
}

/* ---------- 致谢 ---------- */

/*
 * 解析 docs/THANKS.md：第一段是开场白，表格每一行是一位用户（昵称、来自、简述、帮了什么、版本）。
 */
function parseThanks(markdown) {
	const lines = markdown.split("\n").map(l => l.trim());
	const intro = lines.find(l => l !== "" && !l.startsWith("#") && !l.startsWith("|"));
	const rows = lines.filter(l => l.startsWith("|")).map(l => l.slice(1, -1).split("|").map(c => c.trim()));
	if (rows.length < 2 || rows[0][0] !== "昵称") {
		throw new Error("致谢名单的表格格式变了，表头第一列应是「昵称」");
	}
	const people = rows.slice(2).map(cells => {
		if (cells.length !== 5) {
			throw new Error(`致谢名单里列数不对的一行：${cells.join(" | ")}`);
		}
		const [name, from, brief, detail, versions] = cells;
		return {
			name,
			from,
			brief,
			detail,
			versions: versions === "—" ? [] : versions.split("、"),
		};
	});
	return { intro, people };
}

function avatarColor(name) {
	let hash = 0;
	for (const ch of name) {
		hash = (hash * 31 + ch.codePointAt(0)) >>> 0;
	}
	const hue = hash % 360;
	return `linear-gradient(135deg, hsl(${hue} 70% 58%), hsl(${(hue + 50) % 360} 70% 48%))`;
}

function linkIssues(html) {
	// 跳过转义出来的 &#39; 这类字符实体
	return html.replace(/(?<!&)#(\d+)/g, `<a href="${SITE.repo}/issues/$1">#$1</a>`);
}

async function initThanksPage() {
	const container = document.getElementById("thanks");
	if (!container) {
		return;
	}
	let data;
	try {
		data = parseThanks(await fetchData("THANKS.md").then(r => r.text()));
	}
	catch (err) {
		showLoadError(container, ["致谢名单", "credits"], err);
		return;
	}
	const fromGitHub = data.people.filter(p => p.from.includes("GitHub")).length;
	const fromBili = data.people.filter(p => p.from.includes("B 站")).length;
	const shipped = data.people.filter(p => p.versions.length > 0).length;
	// THANKS.md 的开场白只有中文；英文页面的开场白写在页面里，不替换
	if (LANG === "zh") {
		document.getElementById("thanks-intro").innerHTML = inlineMarkdown(data.intro);
	}
	container.innerHTML = `
		<div class="thanks-stats">
			<div class="stat"><b>${data.people.length}</b><span>${T("位用户", "people")}</span></div>
			<div class="stat"><b>${fromBili}</b><span>${T("来自 B 站", "from Bilibili")}</span></div>
			<div class="stat"><b>${fromGitHub}</b><span>${T("来自 GitHub", "from GitHub")}</span></div>
			<div class="stat"><b>${shipped}</b><span>${T("位的反馈已变成改进", "with feedback that shipped")}</span></div>
		</div>
		<div class="people">
			${data.people.map(p => `
				<article class="person">
					<div class="person-top">
						<span class="avatar" style="background:${avatarColor(p.name)}" aria-hidden="true">${escapeHtml(Array.from(p.name)[0].toUpperCase())}</span>
						<div>
							<h3>${escapeHtml(p.name)}</h3>
							<span class="from">${escapeHtml(T(p.from, p.from.replace("B 站", "Bilibili")))}</span>
						</div>
					</div>
					<p${ZH_CONTENT}>${inlineMarkdown(p.brief)}</p>
					<details>
						<summary>${T("帮了什么", "How they helped")}</summary>
						<p${ZH_CONTENT}>${linkIssues(inlineMarkdown(p.detail))}</p>
					</details>
					<div class="versions">${p.versions.map(v => `<span>${escapeHtml(v)}</span>`).join("")}</div>
				</article>`).join("")}
		</div>`;
	openExternalInNewTab(container);
}

/* ---------- 语言提示 ---------- */

const LANGUAGE_HINT_KEY = "language-hint-done";

/*
 * 只在浏览器里记一下已经提示过（或者自己切换过语言），不发送到任何地方。
 * 浏览器禁用了本地存储时记不住，就干脆不提示，免得每打开一页都弹一次。
 */
function languageHintDone() {
	try {
		return localStorage.getItem(LANGUAGE_HINT_KEY) === "1";
	}
	catch {
		return true;
	}
}

function markLanguageHintDone() {
	try {
		localStorage.setItem(LANGUAGE_HINT_KEY, "1");
	}
	catch {
		// 同上：记不住只是下次可能不提示，不影响切换语言
	}
}

/*
 * 中文页面遇到语言设置里没有中文的浏览器时，在顶栏下面用英文提示一次有英文版；不自动跳转。
 */
function initLanguageHint() {
	if (LANG !== "zh" || languageHintDone()) {
		return;
	}
	const languages = navigator.languages && navigator.languages.length > 0 ? navigator.languages : [navigator.language];
	if (languages.some(l => l.toLowerCase().startsWith("zh"))) {
		return;
	}
	markLanguageHintDone();
	const hint = document.createElement("div");
	hint.className = "lang-hint";
	hint.lang = "en";
	hint.innerHTML = `
		<div class="wrap">
			<span>This site is also available in English.</span>
			<a class="btn btn-primary" href="${otherLanguageUrl("en")}" hreflang="en">Switch to English</a>
			<button class="lang-hint-close" type="button" aria-label="Close">×</button>
		</div>`;
	const link = hint.querySelector("a");
	link.addEventListener("click", () => {
		link.href = otherLanguageUrl("en");
	});
	hint.querySelector("button").addEventListener("click", () => hint.remove());
	document.querySelector(".site-header").after(hint);
}

/* ---------- 站外链接 ---------- */

/*
 * 站外链接（B 站、GitHub 等）在新标签页打开。
 * 下载安装包的按钮除外，免得多开一个一闪而过的空白标签页。
 */
function openExternalInNewTab(scope) {
	scope.querySelectorAll("a[href]").forEach(a => {
		if (a.hostname === location.hostname || a.dataset.rel === "download" || a.closest("[data-package]")) {
			return;
		}
		a.target = "_blank";
		a.rel = "noopener";
	});
}

/* ---------- 演示视频与动效 ---------- */

const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/*
 * 常见问题展开、收起的动画：<details> 本身切换时没有过渡，这里用 Web Animations 补一段高度变化，展开时内容淡入。
 * 收起时等动画播完才真正关上；动画中途再点会从当前高度直接反向。
 */
function initFaqAnimation() {
	document.querySelectorAll("details.faq").forEach(details => {
		const summary = details.querySelector("summary");
		const answer = details.querySelector(".answer");
		let animation = null;
		// 箭头跟着 is-open 转，点下去立刻转，不用等收起动画播完
		details.classList.toggle("is-open", details.open);
		details.addEventListener("toggle", () => details.classList.toggle("is-open", details.open));
		if (reduceMotion) {
			return;
		}
		summary.addEventListener("click", event => {
			event.preventDefault();
			const opening = !details.classList.contains("is-open");
			details.classList.toggle("is-open", opening);
			// 上下边框的厚度，动画的高度按 border-box 算
			const border = details.offsetHeight - details.clientHeight;
			const startHeight = details.offsetHeight;
			details.style.overflow = "hidden";
			if (opening) {
				details.open = true;
			}
			const endHeight = summary.offsetHeight + border + (opening ? answer.offsetHeight : 0);
			animation?.cancel();
			animation = details.animate({ height: [`${startHeight}px`, `${endHeight}px`] }, { duration: 300, easing: "cubic-bezier(0.2, 0.7, 0.2, 1)" });
			if (opening) {
				answer.animate({ opacity: [0, 1], transform: ["translateY(-6px)", "none"] }, { duration: 300, easing: "ease-out" });
			}
			animation.onfinish = () => {
				details.open = opening;
				details.style.overflow = "";
				animation = null;
			};
		});
	});
}

function initVideos() {
	const videos = document.querySelectorAll("video[data-autoplay]");
	if (videos.length === 0) {
		return;
	}
	if (reduceMotion) {
		// 系统设置了减少动画：不自动播放，只显示封面，需要时自己点播放
		videos.forEach(v => {
			v.controls = true;
		});
		return;
	}
	// 进入视野才加载并播放，离开就暂停，省流量也省电
	const observer = new IntersectionObserver(entries => {
		entries.forEach(entry => {
			const video = entry.target;
			if (entry.isIntersecting) {
				video.preload = "auto";
				video.play().catch(err => {
					// 浏览器禁止自动播放时（如省电模式）改成手动播放；播放被随后的暂停打断不算问题
					if (err.name === "NotAllowedError") {
						video.controls = true;
					}
					else if (err.name !== "AbortError") {
						console.error(err);
					}
				});
			}
			else {
				video.pause();
			}
		});
	}, { threshold: 0.25 });
	videos.forEach(v => observer.observe(v));
}

function initReveal() {
	const items = document.querySelectorAll(".reveal");
	if (items.length === 0) {
		return;
	}
	const observer = new IntersectionObserver(entries => {
		entries.forEach(entry => {
			if (entry.isIntersecting) {
				entry.target.classList.add("shown");
				observer.unobserve(entry.target);
			}
		});
	}, { threshold: 0.12 });
	items.forEach(el => observer.observe(el));
}

function initHeroTilt() {
	const screen = document.querySelector(".hero-stage .screen");
	if (!screen || reduceMotion) {
		return;
	}
	// 首屏的演示画面先微微后仰，往下滚动时立起来
	const update = () => {
		const progress = Math.min(window.scrollY / 420, 1);
		screen.style.setProperty("--tilt", `${10 * (1 - progress)}deg`);
		screen.style.setProperty("--tilt-scale", String(0.96 + 0.04 * progress));
	};
	window.addEventListener("scroll", update, { passive: true });
	update();
}

renderHeader();
renderFooter();
initLanguageHint();
applyConfigLinks();
openExternalInNewTab(document);
applyRelease();
initChangelogPage();
initLatestChanges();
initThanksPage();
initFaqAnimation();
initVideos();
initReveal();
initHeroTilt();
