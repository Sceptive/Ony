// SPDX-License-Identifier: GPL-2.0-or-later
// Ony
// The script is mRemoteNXT's (App/HTTPView.swift, `injectAutofill`),
// Copyright (c) 2026 Razvan Cremenescu; Ony's changes are marked "Ony:".

//! Fills in a page's logon form with the connection's user name and password: the first
//! visible password field, and the user field nearest it. It sets the values the way a
//! framework (React, Vue) notices, and never submits the form. A form mounted later, as
//! single-page apps do, is waited for, for about 20 seconds.

/// The script for `user` and `password`; None when there is nothing to fill in.
pub fn script(user: &str, password: &str) -> Option<String> {
    if user.is_empty() && password.is_empty() {
        return None;
    }
    // JSON quoting: quotes, backslashes, line ends and any Unicode arrive as typed.
    let quote = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let script = SCRIPT
        .replace("__USER__", &quote(user))
        .replace("__PASS__", &quote(password))
        .replace("__HAS_USER__", if user.is_empty() { "false" } else { "true" })
        .replace("__HAS_PASS__", if password.is_empty() { "false" } else { "true" });
    Some(script)
}

// Ony: the marker is __onyAutofillInstalled (mRemoteNXT's __mrngAutofillInstalled), and the
// values are put in with placeholders rather than Swift interpolation.
const SCRIPT: &str = r#"(function(){
  if (window.__onyAutofillInstalled) return;
  window.__onyAutofillInstalled = true;
  var USER = __USER__, PASS = __PASS__;
  var hasUser = __HAS_USER__, hasPass = __HAS_PASS__;
  var filledPw = false, filledUser = false;
  var attempts = 0, maxAttempts = 60; // ~18s at 300ms

  function visible(el){
    if (!el) return false;
    if (el.disabled || el.readOnly) return false;
    if (el.offsetParent === null && el.type !== 'hidden') {
      // some inputs are position:fixed -> offsetParent is null but they are visible
      var r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return false;
    }
    return true;
  }
  function setVal(el, v){
    if (!el) return;
    try {
      var proto = Object.getPrototypeOf(el);
      var setter = Object.getOwnPropertyDescriptor(proto, 'value');
      if (setter && setter.set) setter.set.call(el, v); else el.value = v;
    } catch(e){ el.value = v; }
    el.dispatchEvent(new Event('input', {bubbles:true}));
    el.dispatchEvent(new Event('change', {bubbles:true}));
    el.dispatchEvent(new KeyboardEvent('keyup', {bubbles:true}));
  }
  function skipped(t){
    return t === 'password' || t === 'hidden' || t === 'submit' || t === 'button' || t === 'checkbox' || t === 'radio';
  }
  function findUserField(pw){
    // Strategy 1: visible input before pw (in the form, or in the document)
    var scope = pw.form || document;
    var inputs = Array.prototype.slice.call(scope.querySelectorAll('input'));
    var before = null;
    for (var i = 0; i < inputs.length; i++) {
      if (inputs[i] === pw) break;
      if (skipped((inputs[i].type || 'text').toLowerCase())) continue;
      if (visible(inputs[i])) before = inputs[i];
    }
    if (before) return before;
    // Strategy 2: visible input AFTER pw (rare, but it happens)
    var idx = inputs.indexOf(pw);
    for (var j = idx + 1; j < inputs.length; j++) {
      if (skipped((inputs[j].type || 'text').toLowerCase())) continue;
      if (visible(inputs[j])) return inputs[j];
    }
    // Strategy 3: match by attributes (name/id/autocomplete/placeholder)
    var hints = ['username','user','login','email','account','userid','uid'];
    for (var k = 0; k < inputs.length; k++) {
      var el = inputs[k];
      if (!visible(el)) continue;
      var attrs = ((el.name||'')+' '+(el.id||'')+' '+(el.autocomplete||'')+' '+(el.placeholder||'')).toLowerCase();
      for (var h = 0; h < hints.length; h++) {
        if (attrs.indexOf(hints[h]) >= 0) return el;
      }
    }
    return null;
  }
  function tryFill(){
    attempts++;
    var pw = null;
    var allPw = document.querySelectorAll('input[type="password"]');
    for (var i = 0; i < allPw.length; i++) { if (visible(allPw[i])) { pw = allPw[i]; break; } }
    if (!pw) return false;
    if (hasPass && !filledPw) { setVal(pw, PASS); filledPw = true; }
    if (hasUser && !filledUser) {
      var uf = findUserField(pw);
      if (uf) { setVal(uf, USER); filledUser = true; }
    }
    return filledPw && (!hasUser || filledUser);
  }
  if (tryFill()) return;
  var iv = setInterval(function(){
    if (tryFill() || attempts >= maxAttempts) clearInterval(iv);
  }, 300);
  // MutationObserver for SPAs that mount the form lazily
  try {
    var mo = new MutationObserver(function(){ if (tryFill()) mo.disconnect(); });
    mo.observe(document.documentElement, {childList:true, subtree:true});
    setTimeout(function(){ mo.disconnect(); }, 20000);
  } catch(e){}
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_values_arrive_quoted_and_nothing_is_filled_without_them() {
        assert_eq!(script("", ""), None);
        let s = script("al\"ice", "p\\a'ss\n</script>").unwrap();
        assert!(s.contains(r#"var USER = "al\"ice", PASS = "p\\a'ss\n</script>";"#), "{s}");
        assert!(s.contains("var hasUser = true, hasPass = true;"));
        for placeholder in ["__USER__", "__PASS__", "__HAS_USER__", "__HAS_PASS__"] {
            assert!(!s.contains(placeholder), "{placeholder} was left");
        }
        let only_pass = script("", "x").unwrap();
        assert!(only_pass.contains("var hasUser = false, hasPass = true;"));
    }
}
