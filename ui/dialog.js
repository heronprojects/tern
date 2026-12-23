  // One dialog for all built-in pages. It stays open until Tern answers through `ternReply`.
  var dlg = null;
  function closeDialog() { if (dlg) { dlg.remove(); dlg = null; } }
  function dialog(title, body, ok, run, danger) {
    closeDialog();
    var box = dlg = document.createElement("div");
    box.className = "dlg";
    box.innerHTML = '<form role="dialog" aria-modal="true" autocomplete="off"><h2>' + esc(title) + "</h2>" + body +
      '<div class="dlg-err" role="alert"></div><div class="dlg-foot"><button type="button" class="btn">Cancel</button>' +
      '<button type="submit" class="btn ' + (danger ? "danger" : "primary") + '">' + esc(ok) + "</button></div></form>";
    document.body.appendChild(box);
    box.querySelector('.dlg-foot button[type="button"]').addEventListener("click", closeDialog);
    box.addEventListener("keydown", function (e) { if (e.key === "Escape") { e.preventDefault(); closeDialog(); } });
    box.querySelector("form").addEventListener("submit", function (e) {
      e.preventDefault();
      box.querySelector(".dlg-err").textContent = "";
      run(function (id) { return box.querySelector("#" + id); });
    });
    var first = box.querySelector("input[type=text]") || box.querySelector('.dlg-foot button[type="button"]');
    first.focus();
    if (first.select) first.select();
  }
  window.ternReply = function (r) {
    if (!dlg) return;
    if (r && r.error) dlg.querySelector(".dlg-err").textContent = r.error;
    else closeDialog();
  };
  function when(secs) {
    return secs ? new Date(secs * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" }) : "";
  }
  function size(n) {
    if (n < 1024) return n + " B";
    var units = ["KB", "MB", "GB", "TB"], i = -1;
    do { n /= 1024; i++; } while (n >= 1024 && i < 3);
    return n.toFixed(n < 10 ? 1 : 0) + " " + units[i];
  }
  // Clicks on [data-do] buttons inside `root`: run(what, id, button). Dangerous ones have
  // data-sure, the question to confirm.
  function actions(root, run) {
    root.addEventListener("click", function (e) {
      var b = e.target.closest("[data-do]");
      if (!b || b.disabled) return;
      var sure = b.getAttribute("data-sure");
      if (sure && b.textContent !== sure) {
        var label = b.textContent;
        b.textContent = sure;
        setTimeout(function () { b.textContent = label; }, 3000);
        return;
      }
      run(b.getAttribute("data-do"), b.getAttribute("data-id"), b);
    });
  }
