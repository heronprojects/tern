  // Downloads, Permissions, Silent Tern and Profiles: these take effect at once, without the
  // save bar. The data comes from Tern and is drawn again after every change.
  var D = null;
  var STATES = [["ask", "Ask"], ["allow", "Allow"], ["block", "Block"]];
  function toggle(id, label, on, note) {
    return '<label class="dlg-check"><input type="checkbox" id="' + id + '"' + (on ? " checked" : "") + "><span>" + label +
      (note ? "<small>" + note + "</small>" : "") + "</span></label>";
  }
  function choice(site, id, state) {
    return '<select data-site="' + esc(site) + '" data-perm="' + esc(id) + '">' + STATES.map(function (s) {
      return '<option value="' + s[0] + '"' + (s[0] === state ? " selected" : "") + ">" + s[1] + "</option>";
    }).join("") + "</select>";
  }

  function drawPermissions() {
    var q = $("perm-filter").value.trim().toLowerCase();
    var sites = D.permissions.filter(function (p) { return p.site.toLowerCase().indexOf(q) !== -1; });
    $("perm-list").innerHTML = sites.length ? sites.map(function (p) {
      var used = D.kinds.filter(function (k) { return p.list[k.id]; });
      return '<details class="site"' + (q || used.length < 3 ? " open" : "") + '><summary><b>' + esc(p.site) + "</b><span>" +
        used.map(function (k) { return esc(k.label) + ": " + esc(p.list[k.id]); }).join(", ") + '</span></summary><div class="perm-grid">' +
        D.kinds.map(function (k) { return "<label>" + esc(k.label) + choice(p.site, k.id, p.list[k.id] || "ask") + "</label>"; }).join("") +
        '</div><button class="btn danger" data-do="perm-clear" data-id="' + esc(p.site) + '">Reset to Ask</button></details>';
    }).join("") : '<div class="none">' + (q ? "No website matches." : "No website has a saved choice yet. Websites ask when they need something.") + "</div>";
  }

  function drawExceptions() {
    $("ex-list").innerHTML = D.exceptions.length ? D.exceptions.map(function (x, i) {
      return '<div class="set"><div class="txt"><label>' + esc(x.domain) + "</label><small>" +
        (x.subdomains ? "With all subdomains" : "Only this exact domain") + " \u00b7 " +
        (x.enabled ? '<span class="warn">Normal connection: sees your real IP address</span>' : "Uses Tor (exception is off)") +
        '</small></div><div class="ctl"><label class="onoff"><input type="checkbox" data-ex="' + i + '"' + (x.enabled ? " checked" : "") +
        "> Enabled</label>" + '<button class="btn" data-do="ex-edit" data-id="' + i + '">Edit</button>' +
        '<button class="btn danger" data-do="ex-delete" data-id="' + i + '" data-sure="Remove?">Remove</button></div></div>';
    }).join("") : '<div class="none">No exceptions. Every website in Silent Tern uses Tor.</div>';
  }

  function drawProfiles() {
    $("pr-list").innerHTML = D.profiles.map(function (p, i) {
      var active = p.id === D.profile;
      return '<div class="set"><div class="txt"><label>' + esc(p.name) + (active ? ' <span class="tag">Active</span>' : "") +
        "</label><small>" + (p.id === "default" ? "First profile" : "Own data folder") + '</small></div><div class="ctl">' +
        (active ? "" : '<button class="btn primary" data-do="pr-switch" data-id="' + i + '">Switch</button>') +
        '<button class="btn" data-do="pr-rename" data-id="' + i + '">Rename</button>' +
        (active || p.id === "default" ? "" : '<button class="btn danger" data-do="pr-delete" data-id="' + i + '">Delete</button>') +
        "</div></div>";
    }).join("");
  }

  window.ternData = function (next) {
    var first = !D;
    D = next;
    $("dl-dir").textContent = D.download_dir;
    $("dl-problem").textContent = D.download_problem || "";
    $("dl-reset").disabled = D.download_dir === D.download_default;
    drawPermissions();
    drawExceptions();
    drawProfiles();
    if (first) jump();
  };

  function exceptionDialog(x) {
    dialog(x ? "Edit website exception" : "Add website", '<label class="dlg-field">Website domain or address' +
      '<input type="text" id="x-domain" spellcheck="false" placeholder="example.com" value="' + esc(x ? x.domain : "") + '"></label>' +
      toggle("x-sub", "Include subdomains", !x || x.subdomains, "Also www.example.com, login.example.com and so on. Never other websites.") +
      toggle("x-on", "Enable exception", !x || x.enabled, "") +
      '<p class="warn">An enabled exception sends this website around Tor, over your normal internet connection. ' +
      "The website sees your real public IP address, and your internet provider can see that you visit it. " +
      "This also applies when other pages load something from this domain.</p>",
      x ? "Save" : "Add website", function (f) {
        var domain = f("x-domain").value.trim();
        // The engine asks for international names in this form.
        try { domain = new URL(/^[a-z]+:\/\//i.test(domain) ? domain : "https://" + domain).hostname || domain; } catch (_) {}
        if (/^(?!https?:)[a-z]+:\/\//i.test(f("x-domain").value.trim())) domain = f("x-domain").value.trim();
        send({ type: "exception_save", old: x ? x.domain : "", domain: domain, subdomains: f("x-sub").checked, enabled: f("x-on").checked });
      });
  }
  function nameDialog(title, label, value, ok, run) {
    dialog(title, '<label class="dlg-field">' + label + '<input type="text" id="x-name" maxlength="60" spellcheck="false" value="' +
      esc(value) + '"></label>', ok, function (f) { run(f("x-name").value); });
  }

  actions($("live"), function (what, id) {
    var profile = D.profiles[Number(id)], exception = D.exceptions[Number(id)];
    if (what === "dl-choose") send({ type: "download_dir_choose" });
    else if (what === "dl-reset") send({ type: "download_dir_reset" });
    else if (what === "dl-open") open("tern://downloads", true);
    else if (what === "perm-clear") send({ type: "permission_clear", site: id });
    else if (what === "perm-add") {
      dialog("Permission for a website", '<label class="dlg-field">Website address<input type="text" id="x-site" spellcheck="false" placeholder="https://example.com"></label>' +
        '<div class="dlg-row"><label class="dlg-field">Permission<select id="x-perm">' + D.kinds.map(function (k) {
          return '<option value="' + esc(k.id) + '">' + esc(k.label) + "</option>";
        }).join("") + '</select></label><label class="dlg-field">Setting<select id="x-state"><option value="allow">Allow</option><option value="block">Block</option></select></label></div>',
        "Save", function (f) {
          send({ type: "permission_set", site: f("x-site").value, id: f("x-perm").value, state: f("x-state").value });
        });
    }
    else if (what === "ex-add") exceptionDialog(null);
    else if (what === "ex-edit") exceptionDialog(exception);
    else if (what === "ex-delete") send({ type: "exception_delete", domain: exception.domain });
    else if (what === "silent") send({ type: "action", action: "silent" });
    else if (what === "pr-add") nameDialog("New profile", "Name", "", "Create", function (n) { send({ type: "profile_create", name: n }); });
    else if (what === "pr-rename") nameDialog("Rename profile", "Name", profile.name, "Rename", function (n) { send({ type: "profile_rename", id: profile.id, name: n }); });
    else if (what === "pr-switch") {
      dialog("Switch to " + profile.name + "?", "<p>Tern saves your open tabs in this profile, closes, and opens again with the data of <b>" + esc(profile.name) +
        "</b>.</p>", "Switch", function () { send({ type: "profile_switch", id: profile.id }); });
    } else if (what === "pr-delete") {
      dialog("Delete " + profile.name + "?", "<p>This deletes the profile with <b>all of its data</b>: history, bookmarks, shortcuts, cookies and website storage, " +
        'permissions, settings, open tabs and its password vault.</p><p class="warn">This cannot be undone. Downloaded files stay.</p>',
        "Delete profile", function () { send({ type: "profile_delete", id: profile.id }); }, true);
    }
  });
  $("live").addEventListener("change", function (e) {
    var t = e.target;
    if (t.hasAttribute("data-perm")) {
      send({ type: "permission_set", site: t.getAttribute("data-site"), id: t.getAttribute("data-perm"), state: t.value });
    } else if (t.hasAttribute("data-ex")) {
      var x = D.exceptions[Number(t.getAttribute("data-ex"))];
      send({ type: "exception_save", old: x.domain, domain: x.domain, subdomains: x.subdomains, enabled: t.checked });
    }
  });
  $("perm-filter").addEventListener("input", drawPermissions);

  // tern://settings#exceptions and so on
  function jump() {
    var el = location.hash.length > 1 && document.getElementById(location.hash.slice(1));
    if (el) el.scrollIntoView({ block: "start" });
  }
  window.addEventListener("hashchange", jump);
  send({ type: "page_data" });
