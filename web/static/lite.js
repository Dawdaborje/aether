/*
 * The `<blocks>` pages (a Wi-Fi sign-in page, for one) for browsers too old for the app; `app.html` loads this instead of it there.
 * It is served as written, not built: only what a browser of 2016 knows (ES5, no flex `gap`, no `inset`). `lite.spec.ts` checks that.
 * It answers to the same rules as `src/lib/blocks`: blocks come from people, so words are drawn as words and every link,
 * colour and picture is checked. A change there belongs here too. Left out: icons, and themes of the app.
 */
/* eslint-disable no-unused-vars, no-empty -- an old browser wants a name in every `catch` */
(function () {
	'use strict';
	var BASE = '/web';
	var FONTS = {
		plex: 'sans-serif',
		noto: 'sans-serif',
		system: 'system-ui, sans-serif',
		serif: 'Georgia, serif',
		rounded: "'Arial Rounded MT Bold', sans-serif",
		mono: 'monospace'
	};
	var CSS =
		'*{box-sizing:border-box}html,body{height:100%;margin:0}' +
		'#p{--a:#0369a1;--oa:#fff;--a2:var(--a);--oa2:var(--oa);--r:12px;position:relative;display:flex;min-height:100%;padding:8px;background:#f3f4f6;color:#111827;font:16px/1.5 system-ui,sans-serif}' +
		'.bk{position:absolute;top:0;right:0;bottom:0;left:0;background-position:center;background-size:cover}' +
		'#c{position:relative;width:100%;max-width:416px;margin:auto;padding:24px 24px 12px;border-radius:var(--r);background:#fff;box-shadow:0 8px 30px rgba(0,0,0,.18)}' +
		'#c>*+*,.half>*+*{margin-top:12px}' +
		'h2,p{margin:0;white-space:pre-line;word-wrap:break-word}h2{font-size:21px;line-height:1.25}h2.s{font-size:18px}h2.l{font-size:32px}p.s{font-size:14px}p.l{font-size:19px}' +
		'.center{text-align:center;margin-left:auto;margin-right:auto}.right{text-align:right;margin-left:auto}' +
		'.pic{display:block;max-width:100%}.pic.s{width:80px}.pic.m{width:144px}.pic.l{width:100%}' +
		'.btn,button{display:flex;align-items:center;justify-content:center;width:100%;min-height:44px;padding:8px 16px;border:2px solid var(--a);border-radius:30px;background:var(--a);color:var(--oa);font:inherit;font-weight:600;text-align:center;text-decoration:none;cursor:pointer}' +
		'.btn.outline{background:transparent;color:inherit}.btn.link{border:0;background:transparent;color:inherit;text-decoration:underline}.btn.auto{display:inline-flex;width:auto}.busy{opacity:.6}' +
		'.logo{height:24px;margin-right:10px;border-radius:4px}' +
		'.band{margin:-24px -24px 0;padding:16px 24px;border-radius:var(--r) var(--r) 0 0;background:linear-gradient(115deg,var(--a) 45%,var(--a2) 55%);color:#fff;text-align:center}' +
		'.band strong,.band span{display:block}.band strong{font-size:22px;line-height:1.2}.band span{font-size:15px}' +
		'.band img{display:block;width:112px;height:112px;margin:0 auto 4px;padding:14px;clip-path:circle();background:#fff;object-fit:contain}' +
		'.band a{display:inline-block;margin-top:6px;padding:6px 14px;border-radius:32px;background:#fff;color:var(--a2);font-size:13px;font-weight:700;text-decoration:none}' +
		'.sp{height:24px}.sp.s{height:8px}.sp.l{height:48px}hr{border:0;border-top:1px solid rgba(128,128,128,.4)}' +
		'table{width:100%;border-collapse:collapse;font-size:14px}th,td{padding:6px 9px;border:1px solid rgba(128,128,128,.4);text-align:left;vertical-align:top;word-break:break-word}th{border-bottom:2px solid var(--a)}' +
		'form>*+*{margin-top:6px}label{display:block;font-size:14px;font-weight:600}' +
		'input[type=text],input[type=tel]{display:block;width:100%;min-height:44px;padding:8px 20px;border:1px solid rgba(128,128,128,.8);border-radius:30px;background:transparent;color:inherit;font:inherit;font-size:18px}' +
		'fieldset{margin:0;padding:0;border:1px solid rgba(128,128,128,.5);border-radius:var(--r)}legend{padding:0 6px;margin-left:10px;font-size:14px;font-weight:600}' +
		'.opt{display:flex;align-items:center;min-height:48px;padding:0 15px;font-size:16px}.opt+.opt{border-top:1px solid rgba(128,128,128,.3)}.opt input{width:19px;height:19px;margin:0 11px 0 0}' +
		'.al{padding:12px;border-radius:var(--r);background:#fee2e2;color:#7f1d1d}' +
		'.cards,.logos ul{display:flex;flex-wrap:wrap;margin:0 -5px;padding:0;list-style:none}.cards li{flex:1 1 50%;min-width:130px;padding:5px;display:flex}.cards.two li{flex-basis:0}.cards.rows li,.cards .mk{flex-basis:100%}.cards.two .mk{flex-basis:0}' +
		'.cards li:nth-child(even){--a:var(--a2);--oa:var(--oa2)}.cards a{display:flex;flex-direction:column;flex:1;min-width:0;padding:8px 10px;border:2px solid var(--a);border-radius:var(--r);color:inherit;text-decoration:none}.cards .mk a{border-width:3px}' +
		'.cards .price{color:var(--a);font-size:26px;font-weight:800;line-height:1.2}.cards small{opacity:.75}.cards .act{margin-top:auto;padding:9px 5px;border-radius:30px;background:var(--a);color:var(--oa);font-weight:600;text-align:center}.cards .badge{align-self:flex-start;padding:2px 10px;border-radius:16px;background:var(--a);color:var(--oa);font-size:13px;font-weight:600}' +
		'.logos{text-align:center;font-size:14px}.logos>span{color:var(--a2);font-weight:700}.logos ul{justify-content:center}.logos li{width:72px;margin:3px;padding:6px 0;border:1px solid rgba(128,128,128,.3);border-radius:6px;font-size:11px;font-weight:600}.logos .logo{display:block;margin:0 auto 4px}' +
		'.code{padding:12px;border:2px dashed var(--a);border-radius:var(--r);font:700 34px/1.2 monospace;text-align:center;-webkit-user-select:all;user-select:all}' +
		'.fig{display:flex;flex-wrap:wrap;justify-content:space-between}.fig strong{margin-left:16px}.bar{flex-basis:100%;height:8px;margin-top:4px;overflow:hidden;border-radius:16px;background:rgba(128,128,128,.3)}.bar div{height:100%;background:var(--a)}' +
		'.cols{display:flex}.half{flex:1;min-width:0}.half+.half{margin-left:12px}' +
		'a:focus,button:focus,input:focus{outline:3px solid var(--a);outline-offset:2px}';

	var info = null; // what the server says of this page
	var spec = {}; // its `<blocks>` element
	var answer = null;
	var drawn = '';
	var pictures = {};
	var timer;

	function has(o, k) {
		return Object.prototype.hasOwnProperty.call(o, k);
	}
	function str(v) {
		return typeof v === 'string' ? v : '';
	}
	function list(v) {
		return Array.isArray(v) ? v : [];
	}
	function names(v) {
		return str(v).split(',').map(function (n) { return n.trim(); }).filter(Boolean);
	}
	function pick(v, allowed) {
		return allowed.indexOf(v) < 0 ? '' : v;
	}
	/** An element with words in it; words never become HTML. */
	function el(tag, cls, words) {
		var e = document.createElement(tag);
		if (cls) e.className = cls;
		if (words != null) e.textContent = words;
		return e;
	}
	function add(to, e) {
		if (e) to.appendChild(e);
		return e;
	}

	/* ---- what may be on a page: the rules of safe.ts ---- */
	function colorOf(v) {
		return typeof v === 'string' && /^#[0-9a-f]{6}$/i.test(v) ? v : '';
	}
	function inkOn(color) {
		var c = [1, 3, 5].map(function (at) {
			var x = parseInt(color.slice(at, at + 2), 16) / 255;
			return x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
		});
		return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] > 0.3 ? '#111827' : '#ffffff';
	}
	function isLocal(v) {
		if (typeof v !== 'string' || !/^https?:\/\/[^\s\\]+$/.test(v)) return false;
		var url;
		try {
			url = new URL(v);
		} catch (e) {
			return false;
		}
		if (url.username || url.password) return false;
		var ip = /^(\d+)\.(\d+)\.\d+\.\d+$/.exec(url.hostname);
		if (ip) {
			var a = Number(ip[1]), b = Number(ip[2]);
			return a === 10 || (a === 192 && b === 168) || (a === 172 && b >= 16 && b <= 31);
		}
		var here = location.hostname.split('.');
		var name = here.shift();
		if (here.length > 1 && !url.port && url.hostname === name + '-wifi.' + here.join('.')) return true;
		return /^[a-z0-9-]+(\.(lan|local|home))?$/i.test(url.hostname);
	}
	function hrefOf(link, values) {
		link = link || {};
		var to = typeof link.from === 'string' ? values[link.from] : link.value;
		if (typeof to !== 'string') return null;
		switch (link.kind) {
			case 'web':
				return /^https:\/\/[a-z0-9.:-]+([/?#][^\s\\]*)?$/i.test(to) ? to : null;
			case 'phone':
				return /^\+?\d{5,15}$/.test(to) ? 'tel:' + to : null;
			case 'whatsapp':
				return /^\+?\d{5,15}$/.test(to) ? 'https://wa.me/' + to.replace('+', '') : null;
			case 'route':
				return /^\/(?![/\\])[^\s\\]*$/.test(to) ? BASE + to : null;
			case 'local':
				return isLocal(to) ? to : null;
		}
		return null;
	}
	function pictureUrl(a) {
		a = a || {};
		if (['image/png', 'image/jpeg', 'image/webp', 'image/svg+xml'].indexOf(a.type) < 0) return null;
		if (typeof a.data !== 'string' || !/^[A-Za-z0-9+/]+={0,2}$/.test(a.data)) return null;
		return 'data:' + a.type + ';base64,' + a.data;
	}
	function format(v, as, of) {
		if (!v) return '';
		if (as === 'bytes' && Number(of) > 0) {
			var used = format(v, as);
			return used && used + ' of ' + format(of, as);
		}
		if (as !== 'duration' && as !== 'bytes') return String(v);
		var n = Number(v);
		if (!isFinite(n) || n < 0) return '';
		if (as === 'bytes')
			return n >= 1e9 ? +(n / 1e9).toFixed(1) + ' GB' : n >= 1e6 ? +(n / 1e6).toFixed(1) + ' MB' : Math.round(n / 1e3) + ' KB';
		var units = [[Math.floor(n / 86400), 'd'], [Math.floor(n / 3600) % 24, 'h'], [Math.floor(n / 60) % 60, 'min'], [Math.floor(n) % 60, 's']];
		var at = 0;
		while (at < 4 && !units[at][0]) at++;
		if (at === 4) return '0 s';
		return units.slice(at, at + 2).filter(function (u, i) {
			return u[0] > 0 && (i === 0 || u[1] !== 's');
		}).map(function (u) { return u.join(' '); }).join(' ');
	}

	/* ---- kept in this browser, and read from the address ---- */
	function cookie(name) {
		var all = document.cookie.split('; ');
		for (var i = 0; i < all.length; i++)
			if (all[i].indexOf(name + '=') === 0) {
				try {
					return decodeURIComponent(all[i].slice(name.length + 1));
				} catch (e) {
					return '';
				}
			}
		return '';
	}
	function remembered(name) {
		return typeof name === 'string' ? cookie('aether_kept_' + name) : '';
	}
	function remember(values) {
		Object.keys(values || {}).forEach(function (name) {
			var v = values[name];
			if (!/^[a-z_]{1,20}$/.test(name) || typeof v !== 'string' || v.length > 200) return;
			document.cookie = 'aether_kept_' + name + '=' + encodeURIComponent(v) + '; Path=/; Max-Age=' + (v ? 86400 : 0) + '; SameSite=Lax' + (location.protocol === 'https:' ? '; Secure' : '');
		});
	}
	/** The named values of `a=1&b=2`; the others are left where they are. */
	function values(from, wanted, max) {
		var out = {};
		from.slice(1).split('&').forEach(function (pair) {
			var at = pair.indexOf('=');
			var name = pair.slice(0, at);
			if (at < 1 || wanted.indexOf(name) < 0 || has(out, name)) return;
			try {
				var v = decodeURIComponent(pair.slice(at + 1).replace(/\+/g, ' '));
				if (v) out[name] = max ? v.slice(0, max) : v;
			} catch (e) {}
		});
		return out;
	}
	function merge() {
		var out = {};
		for (var i = 0; i < arguments.length; i++)
			for (var k in arguments[i] || {}) if (has(arguments[i], k)) out[k] = arguments[i][k];
		return out;
	}
	function deviceType() {
		var a = navigator.userAgent;
		if (/iPhone|iPod/.test(a)) return 'iPhone';
		if (/iPad/.test(a)) return 'iPad';
		if (/Android/.test(a)) return /Mobile/.test(a) ? 'Android phone' : 'Android tablet';
		if (/Windows/.test(a)) return 'Windows PC';
		if (/Macintosh/.test(a)) return 'Mac';
	}

	/* ---- the server ---- */
	/** `done(status, answer)`; status 0 is no answer. */
	function ask(method, url, body, done) {
		var x = new XMLHttpRequest();
		x.open(method, url);
		x.timeout = 20000;
		x.setRequestHeader('Accept', 'application/json');
		if (body) {
			x.setRequestHeader('Content-Type', 'application/json');
			x.setRequestHeader('X-CSRF-Token', cookie('aether_csrf'));
		}
		x.onreadystatechange = function () {
			if (x.readyState !== 4) return;
			var data = null;
			try {
				data = JSON.parse(x.responseText);
			} catch (e) {}
			done(x.status, data);
		};
		x.send(body ? JSON.stringify(body) : null);
	}
	/** Calls a function of the page's plugin; `done(error, answer)`. */
	function call(fn, input, done, again) {
		function go() {
			var dot = fn.indexOf('.');
			var path = dot > 0 ? [fn.slice(0, dot), fn.slice(dot + 1)] : [info.plugin, fn];
			ask('POST', '/api/plugins/' + path.map(encodeURIComponent).join('/'), input, function (status, data) {
				if (status >= 200 && status < 300) return done(null, data);
				// The page stood open longer than its token lives: the refusal brought a new one.
				if (status === 403 && data && data.error === 'csrf' && !again) return call(fn, input, done, true);
					if (data && data.error === 'csrf') return done('This page could not be opened. Try again.');
				done(data && typeof data.error === 'string' ? data.error : status ? 'The request failed (' + status + ').' : 'The server could not be reached.');
			});
		}
		if (cookie('aether_csrf')) go();
		else ask('GET', '/api/auth/methods', null, go);
	}
	/** What every call of this page carries: the address's own values. */
	function args() {
		var query = values(location.search, names((info.page || {}).query));
		return merge(info.params, Object.keys(query).length ? { query: query } : null);
	}
	function known() {
		return merge(values(location.hash, names(spec.fragment), 500), answer && answer.values);
	}

	/* ---- drawing ---- */
	function picture(e, id, show) {
		if (!id || !spec.picture) return;
		function put() {
			if (pictures[id]) show(pictures[id]);
		}
		if (has(pictures, id)) return put();
		call(spec.picture, { id: id }, function (error, a) {
			pictures[id] = error ? null : pictureUrl(a);
			put();
		});
	}
	function img(cls, id, alt) {
		var e = el('img', cls);
		e.alt = alt;
		// Its place until it is here, so that a late logo does not move the code box.
		e.style.visibility = 'hidden';
		picture(e, id, function (url) {
			e.src = url;
			e.style.visibility = '';
		});
		return e;
	}
	function logo(name) {
		if (typeof name !== 'string' || !/^[a-z0-9_]+(\/[a-z0-9_]+)?$/.test(name)) return null;
		var e = el('img', 'logo');
		e.alt = '';
		e.onerror = function () { e.style.display = 'none'; };
		e.src = BASE + '/bridges/' + name + '.svg';
		return e;
	}
	/** On its way to another address: a second tap must not ask twice, and after 15 seconds it may try again. */
	function leaving(done) {
		var t = setTimeout(end, 15000);
		function end() {
			clearTimeout(t);
			removeEventListener('pageshow', end);
			done();
		}
		addEventListener('pageshow', end);
	}
	function button(b, v) {
		var href = hrefOf(b.link, v);
		if (!href) return null;
		var e = el('a', 'btn ' + pick(b.style, ['outline', 'link']) + (b.width === 'auto' ? ' auto' : ''));
		var color = colorOf(b.color);
		if (color) {
			e.style.setProperty('--a', color);
			e.style.setProperty('--oa', inkOn(color));
		}
		e.href = href;
		add(e, logo(b.logo));
		var words = add(e, el('span', '', str(b.text)));
		var asked = false, busy = false;
		e.onclick = function (event) {
			if (busy) return event.preventDefault();
			if (str(b.again) && !asked) {
				asked = true;
				words.textContent = str(b.again);
				return event.preventDefault();
			}
			if (b.link.kind !== 'local') return;
			var was = words.textContent;
			busy = true;
			words.textContent = 'Loading…';
			leaving(function () {
				busy = false;
				words.textContent = was;
			});
		};
		return e;
	}
	function form(b) {
		var f = el('form'), error = el('p', 'al'), send = el('button'), n = 0;
		error.setAttribute('role', 'alert');
		list(b.fields).forEach(function (field) {
			var name = str(field.name);
			if (field.type === 'choice') {
				var set = add(f, el('fieldset'));
				add(set, el('legend', '', str(field.label)));
				list(field.options).forEach(function (o, at) {
					var l = add(set, el('label', 'opt')), r = add(l, el('input'));
					r.type = 'radio';
					r.name = name;
					r.value = str(o.value);
					r.checked = at === 0;
					add(l, logo(o.logo));
					l.appendChild(document.createTextNode(str(o.label)));
				});
				return;
			}
			var label = add(f, el('label', '', str(field.label))), i = add(f, el('input'));
			i.type = field.type === 'tel' ? 'tel' : 'text';
			i.name = name;
			i.id = label.htmlFor = 'f-' + str(b.id) + '-' + n++;
			i.value = remembered(field.remember);
			i.placeholder = str(field.placeholder);
			i.maxLength = 200;
			i.required = field.type === 'code';
			i.setAttribute('autocomplete', field.type === 'tel' ? 'tel' : 'off');
			if (field.type === 'code') {
				i.setAttribute('autocapitalize', 'characters');
				i.spellcheck = false;
			}
			if (field.remember) i.onfocus = function () { i.select(); };
		});
		add(send, logo(b.logo));
		var words = add(send, el('span', '', str(b.button) || 'OK'));
		f.appendChild(send);
		f.onsubmit = function (event) {
			event.preventDefault();
			if (send.disabled) return;
			send.disabled = true;
			send.className = 'busy';
			words.textContent = 'Loading…';
			if (error.parentNode) f.removeChild(error);
			function ready() {
				send.disabled = false;
				send.className = '';
				words.textContent = str(b.button) || 'OK';
			}
			var typed = {};
			[].forEach.call(f.elements, function (i) {
				if (i.name && (i.type !== 'radio' || i.checked)) typed[i.name] = i.value;
			});
			(b.act || submit)(typed, function (problem) {
				ready();
				if (!problem) return;
				error.textContent = problem;
				f.insertBefore(error, send);
			}, String(b['function'] || ''));
		};
		return f;
	}
	function submit(typed, done, fn) {
		if (!fn) return done();
		call(fn, merge(args(), typed), function (error, go) {
			if (error) return done(error);
			go = go || {};
			if (typeof go.open_url === 'string' && (go.open_url.indexOf('https://') === 0 || isLocal(go.open_url))) {
				location.assign(go.open_url);
				leaving(done);
			} else if (typeof go.open_page === 'string' && /^\/(?![/\\])/.test(go.open_page)) {
				location.assign(BASE + go.open_page);
				leaving(done);
			} else {
				done();
				load();
			}
		});
	}
	function draw(b, v) {
		var e, url, i;
		var size = pick(b.size, ['s', 'm', 'l']) || 'm';
		var place = size + ' ' + (pick(b.align, ['left', 'center', 'right']) || 'left');
		switch (b.type) {
			case 'image':
				return str(b.image) ? img('pic ' + place, b.image, str(b.alt)) : null;
			case 'band':
				e = el('div', 'band');
				if (str(b.image)) add(e, img('', b.image, str(b.alt) || str(b.title)));
				if (str(b.title)) add(e, el('strong', '', b.title));
				if (str(b.subtitle)) add(e, el('span', '', b.subtitle));
				list(b.links).forEach(function (l) {
					url = hrefOf(l.link, v);
					if (url) add(e, el('a', '', str(l.text))).href = url;
				});
				return e;
			case 'heading':
			case 'text':
				e = el(b.type === 'text' ? 'p' : 'h2', place, str(b.text));
				e.style.color = colorOf(b.color);
				return e;
			case 'button':
				return button(b, v);
			case 'table':
				e = el('table');
				list(b.cells).filter(Array.isArray).forEach(function (row, r) {
					var tr = add(e, el('tr'));
					row.forEach(function (cell) { add(tr, el(b.header === true && r === 0 ? 'th' : 'td', '', str(cell))); });
				});
				return e;
			case 'space':
				return el('div', 'sp ' + size);
			case 'line':
				return el('hr');
			case 'form':
				return form(b);
			case 'cards':
				var items = list(b.items);
				if (!items.length) return el('p', '', str(b.empty));
				e = el('ul', 'cards' + (b.layout === 'list' ? ' rows' : items.length === 2 ? ' two' : ''));
				items.forEach(function (item) {
					var a = add(add(e, el('li', str(item.badge) ? 'mk' : '')), el('a'));
					url = hrefOf(item.link, v);
					if (url) a.href = url;
					if (str(item.badge)) add(a, el('span', 'badge', item.badge));
					add(a, el('strong', '', str(item.title)));
					add(a, el('span', 'price', str(item.detail)));
					if (item.note) add(a, el('small', '', str(item.note)));
					if (str(item.action)) add(a, el('span', 'act', item.action));
				});
				return e;
			case 'logos':
				e = el('div', 'logos');
				if (str(b.text)) add(e, el('span', '', b.text));
				var ul = add(e, el('ul'));
				list(b.items).forEach(function (item) {
					var li = add(ul, el('li'));
					add(li, logo(item.logo));
					li.appendChild(document.createTextNode(str(item.label)));
				});
				return e;
			case 'code':
				return el('p', 'code', str(b.text));
			case 'figure':
				var raw = str(b.from) ? v[b.from] : str(b.value), whole = v[str(b.of)];
				url = format(raw, b.format, whole);
				if (!url) return null;
				e = el('div', 'fig');
				add(e, el('span', '', str(b.label)));
				add(e, el('strong', '', url));
				if (b.bar === true && Number(whole) > 0 && Number(raw) >= 0) {
					i = add(add(e, el('div', 'bar')), el('div'));
					i.parentNode.setAttribute('aria-hidden', 'true');
					i.style.width = Math.min(100, (raw / whole) * 100) + '%';
				}
				return e;
			case 'alert':
				var message = str(b.from) ? v[b.from] : str(b.text);
				if (!message) return null;
				e = el('p', 'al', message);
				e.setAttribute('role', 'alert');
				return e;
			case 'columns':
				e = el('div', 'cols');
				['left', 'right'].forEach(function (side) {
					var half = add(e, el('div', 'half'));
					list(b[side]).forEach(function (x) { add(half, draw(x, v)); });
				});
				return e;
		}
		return null;
	}
	function paint(theme, blocks, v) {
		// A page that looks again every few seconds is only drawn again when something changed.
		var now = JSON.stringify([theme, blocks, v]);
		if (now === drawn) return;
		drawn = now;
		theme = theme || {};
		var back = theme.background || {}, page = el('div'), card = el('div'), typed = {}, focus = document.activeElement && document.activeElement.id;
		page.id = 'p';
		card.id = 'c';
		var a = colorOf(theme.accent), a2 = colorOf(theme.accent2) || a, radius = Number(theme.radius);
		if (a) {
			page.style.setProperty('--a', a);
			page.style.setProperty('--oa', inkOn(a));
		}
		if (a2) {
			page.style.setProperty('--a2', a2);
			page.style.setProperty('--oa2', inkOn(a2));
		}
		if (radius >= 0 && radius <= 32) page.style.setProperty('--r', radius + 'px');
		page.style.color = colorOf(theme.text);
		page.style.backgroundColor = colorOf(back.color);
		card.style.backgroundColor = colorOf(theme.card);
		if (typeof theme.font === 'string' && has(FONTS, theme.font)) page.style.fontFamily = FONTS[theme.font];
		if (back.kind === 'image') {
			var image = add(page, el('div', 'bk')), dim = add(page, el('div', 'bk'));
			picture(image, str(back.image), function (url) {
				image.style.backgroundImage = "url('" + url + "')";
				dim.style.background = 'rgba(0,0,0,' + Math.min(90, Math.max(0, Number(back.dim) || 0)) / 100 + ')';
			});
		}
		list(blocks).forEach(function (b) { add(card, draw(b || {}, v)); });
		page.appendChild(card);
		// What a guest is typing stays.
		[].forEach.call(document.querySelectorAll('input:not([type=radio])'), function (i) { typed[i.id] = i.value; });
		var old = document.getElementById('p');
		if (old) document.body.replaceChild(page, old);
		else document.body.appendChild(page);
		Object.keys(typed).forEach(function (id) {
			var i = document.getElementById(id);
			if (i) i.value = typed[id];
		});
		if (focus && typed[focus] != null && document.getElementById(focus)) document.getElementById(focus).focus();
	}
	function say(words) {
		paint({}, [{ type: 'alert', text: words }], {});
	}
	/** Nothing came: a guest at a router can still give it the code, without us. */
	function failed(words) {
		var login = values(location.search, ['login']).login;
		var blocks = [{ type: 'alert', text: words }];
		if (isLocal(login))
			blocks.push({
				id: 'own', type: 'form', button: 'Connect',
				fields: [{ name: 'code', label: 'Your code', type: 'code', remember: 'code' }],
				act: function (typed, done) {
					var code = encodeURIComponent(typed.code.replace(/[\s-]/g, '').toUpperCase());
					location.assign(login + (login.indexOf('?') < 0 ? '?' : '&') + 'username=' + code + '&password=' + code);
					leaving(done);
				}
			});
		blocks.push({
			type: 'form',
			button: 'Try again',
			act: function () {
				location.reload();
			}
		});
		paint({}, blocks, {});
	}
	function load() {
		clearTimeout(timer);
		var send = names(spec.send), wanted = send.filter(function (n) { return names(spec.fragment).indexOf(n) >= 0; }), kept = {};
		wanted.forEach(function (n) {
			var v = remembered(n);
			if (v) kept[n] = v;
		});
		var device = send.indexOf('device_type') >= 0 && deviceType();
		call(spec.source, merge(device ? { device_type: device } : null, kept, values(location.hash, wanted, 500), args(), { page: str(spec.name) }), function (error, data) {
			if (!error) {
				answer = data || {};
				remember(answer.remember);
			} else if (!answer) return failed(error);
			paint(answer.theme, answer.blocks, known());
			var secs = Number(answer.refresh_secs);
			if (secs >= 2) timer = setTimeout(load, secs * 1000);
		});
	}
	function start() {
		add(document.head, el('style', '', CSS));
		paint({}, [{ type: 'text', align: 'center', text: 'Loading…' }], {});
		ask('GET', '/api/ui/pages' + location.pathname.slice(BASE.length), null, function (status, data) {
			info = data;
			spec = list(data && data.page && data.page.children).filter(function (n) { return n.type === 'blocks'; })[0];
			if (status === 200 && spec) {
				document.title = str(data.title);
				addEventListener('hashchange', load);
				return load();
			}
			spec = {};
			document.title = 'Aether';
			if (!status || status >= 500) failed('This page did not load.');
			else say('This browser is too old for this page. Update it, or open the page in a newer one.');
		});
	}
	if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
	else start();
})();
