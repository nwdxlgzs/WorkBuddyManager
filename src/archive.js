// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// License text and disclaimer included in this HTML document.
// ES5, with a fully readable document before enhancement or when scripts are blocked.
(function () {
  'use strict';
  var doc = document;
  var root = doc.documentElement;
  if (!doc.querySelectorAll || !doc.addEventListener || !root.classList) return;
  function byId(id) { return doc.getElementById(id); }
  function each(nodes, fn) {
    for (var i = 0; i < nodes.length; i++) fn(nodes[i], i);
  }
  function hide(node, yes) {
    if (yes) node.setAttribute('hidden', 'hidden');
    else node.removeAttribute('hidden');
  }
  function flag(node, name, yes) {
    if (yes) node.classList.add(name);
    else node.classList.remove(name);
  }
  function control(parent, title, handler) {
    var button = doc.createElement('button');
    button.type = 'button';
    button.textContent = title;
    button.onclick = handler;
    parent.appendChild(button);
    return button;
  }
  function toolbar(parent, content) {
    var bar = doc.createElement('div');
    bar.className = 'pager';
    var label = doc.createElement('span');
    label.setAttribute('aria-live', 'polite');
    bar.appendChild(label);
    parent.insertBefore(bar, content);
    return bar;
  }
  var articles = doc.querySelectorAll('article');
  var links = doc.querySelectorAll('nav a');
  var query = byId('query');
  var summary = byId('summary');
  var initial = summary.textContent;
  var current = -1;
  function locate() {
    var i, article, bounds, candidate = -1, first = -1;
    var bottom = Math.ceil((window.pageYOffset || root.scrollTop) + window.innerHeight) >= root.scrollHeight;
    for (i = 0; i < articles.length; i++) {
      article = articles[i];
      if (article.hasAttribute('hidden')) continue;
      if (first < 0) first = i;
      bounds = article.getBoundingClientRect();
      if (bottom && '#' + article.id === location.hash && bounds.top >= 0) {
        candidate = i;
        break;
      }
      if (candidate < 0 && bounds.bottom > 90) {
        candidate = i;
        if (!bottom) break;
      }
    }
    if (candidate < 0) candidate = first;
    if (candidate === current) return;
    current = candidate;
    each(links, function (link, j) {
      flag(link, 'active', j === current);
      if (j === current) link.setAttribute('aria-current', 'location');
      else link.removeAttribute('aria-current');
    });
  }
  var searchTimer;
  query.addEventListener('input', function () {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(function () {
      var key = query.value.trim().toLowerCase();
      var count = 0;
      each(articles, function (article, i) {
        var match = !key;
        if (!match) {
          var nodes = article.querySelectorAll('h1,.body > span,.body code');
          for (var n = 0; n < nodes.length; n++) {
            if (nodes[n].textContent.toLowerCase().indexOf(key) !== -1) { match = true; break; }
          }
        }
        hide(article, !match);
        hide(links[i], !match);
        if (match) count++;
      });
      summary.textContent = key ? '匹配 ' + count + ' / ' + articles.length + ' 个对话' : initial;
      hide(byId('empty'), count > 0);
      window.scrollTo(0, 0);
      locate();
    }, 140);
  });
  window.addEventListener('hashchange', locate);
  window.addEventListener('resize', locate);
  window.addEventListener('scroll', locate);
  locate();
  byId('print').onclick = function () { window.print(); };
  byId('theme').onclick = function () {
    this.textContent = root.classList.toggle('dark') ? '浅色模式' : '深色模式';
  };
  each(doc.querySelectorAll('button.copy'), function (button) {
    var parent = button.parentNode.parentNode;
    var value = parent.querySelector('code') || parent.querySelector('pre');
    var label = button.textContent;
    var timer;
    function notify(s) {
      clearTimeout(timer);
      button.textContent = s;
      timer = setTimeout(function () { button.textContent = label; }, 2000);
    }
    function select() {
      try {
        var range = doc.createRange();
        range.selectNodeContents(value);
        var selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        notify('已选中，请复制');
      } catch (err) { notify('请手动复制'); }
    }
    button.onclick = function () {
      try {
        if (!navigator.clipboard || !navigator.clipboard.writeText) return select();
        navigator.clipboard.writeText(value.textContent).then(function () { notify('已复制'); }, select);
      } catch (err) { select(); }
    };
  });

  // Older web views may treat details as an ordinary, always-visible element.
  var nativeDetails = 'open' in doc.createElement('details');
  function disclose(item, open) {
    if (open) item.setAttribute('open', 'open');
    else item.removeAttribute('open');
    if (!nativeDetails) item.firstElementChild.setAttribute('aria-expanded', String(open));
  }
  if (!nativeDetails) {
    each(doc.querySelectorAll('details'), function (item) {
      var title = item.firstElementChild;
      title.tabIndex = 0;
      title.setAttribute('role', 'button');
      title.onclick = function (e) { e.preventDefault(); disclose(item, !item.hasAttribute('open')); };
      title.onkeydown = function (e) {
        if (e.keyCode === 13 || e.keyCode === 32) { e.preventDefault(); title.click(); }
      };
      disclose(item, false);
    });
    root.classList.add('custom-details');
  }
  if (byId('expand')) {
    byId('expand').onclick = function () {
      each(doc.querySelectorAll('article:not([hidden]) .activity > details'), function (item) { disclose(item, true); });
      locate();
    };
    byId('collapse').onclick = function () {
      each(doc.querySelectorAll('article:not([hidden]) details'), function (item) { disclose(item, false); });
      locate();
    };
  }
  each(doc.querySelectorAll('.run'), function (run) {
    var steps = run.querySelectorAll('.step');
    if (steps.length <= 8) return;
    var bar = toolbar(run, run.querySelector('.steps'));
    var start = 0;
    var prev = control(bar, '上一组', function () { showPage(start - 8); });
    var next = control(bar, '下一组', function () { showPage(start + 8); });
    function showPage(n) {
      start = n;
      each(steps, function (step, i) { hide(step, i < n || i >= n + 8); });
      prev.disabled = !n;
      next.disabled = n + 8 >= steps.length;
      bar.firstChild.textContent = '第 ' + (n + 1) + ' – ' + Math.min(n + 8, steps.length) + ' 步，共 ' + steps.length + ' 步';
    }
    showPage(0);
  });
  each(doc.querySelectorAll('.gallery'), function (gallery) {
    var photos = gallery.querySelector('.photos');
    var frames = photos.children;
    var bar = toolbar(gallery, photos);
    var index = 0;
    var zoom = control(bar, '放大', function () { magnify(!photos.classList.contains('zoom')); });
    var prev = control(bar, '上一张', function () { display(index - 1); });
    var next = control(bar, '下一张', function () { display(index + 1); });
    hide(prev, frames.length < 2);
    hide(next, frames.length < 2);
    function magnify(on) {
      flag(photos, 'zoom', on);
      photos.scrollTop = 0;
      photos.scrollLeft = on ? (photos.scrollWidth - photos.clientWidth) / 2 : 0;
      zoom.textContent = on ? '缩小' : '放大';
      zoom.setAttribute('aria-pressed', String(on));
    }
    function display(n) {
      index = n;
      each(frames, function (frame, i) { hide(frame, i !== n); });
      bar.firstChild.textContent = (n + 1) + ' / ' + frames.length;
      hide(zoom, !frames[n].querySelector('img'));
      prev.disabled = !n;
      next.disabled = n === frames.length - 1;
      magnify(false);
    }
    photos.onclick = function (e) { if (e.target.tagName === 'IMG') zoom.click(); };
    each(gallery.parentNode.querySelectorAll('.jump'), function (button) {
      button.onclick = function () {
        disclose(gallery, true);
        display(Number(button.getAttribute('data-image')));
        gallery.firstElementChild.focus();
        gallery.scrollIntoView(true);
      };
    });
    display(0);
  });
  var printHidden = null;
  window.addEventListener('beforeprint', function () {
    if (printHidden) return;
    printHidden = doc.querySelectorAll('article:not([hidden]) .run[open] .step[hidden], article:not([hidden]) .gallery[open] figure[hidden]');
    each(printHidden, function (item) { hide(item, false); });
    each(doc.querySelectorAll('.gallery[open] img'), function (img) { img.setAttribute('loading', 'eager'); });
  });
  window.addEventListener('afterprint', function () {
    if (printHidden) each(printHidden, function (item) { hide(item, true); });
    printHidden = null;
  });
  root.classList.add('interactive');
}());
