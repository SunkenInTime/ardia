import assert from "node:assert/strict";
import { test } from "node:test";
import { production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const windows = "third_party/gpui/gpui_windows/src";
const platformPath = `${windows}/platform.rs`;
const utilPath = `${windows}/util.rs`;
const nonRudePath = `${windows}/fast/non_rude.rs`;
const windowPaths = [platformPath, `${windows}/window.rs`];

const naming = (source, name) => rust(windows).filter((path) => new RegExp(`\\b${name}\\s*\\(`).test(production(source(path))));

function checkOleEndsLast(source) {
  const platform = production(source(platformPath));
  assert.match(platform, /pub struct WindowsPlatform \{[^}]*\b_ole: OleApartment,\s*\}/, "OLE is the platform's last field, so every COM object the platform holds is released first (#19979)");
  assert.match(platform, /let ole = OleApartment::new\(\)/, "a platform that fails to start leaves OLE through the same guard");
  for (const name of ["OleInitialize", "OleUninitialize"]) assert.deepEqual(naming(source, name), [utilPath], `${name} is called only by OleApartment`);
  assert.match(production(source(utilPath)), /impl Drop for OleApartment \{\s*fn drop\(&mut self\) \{\s*unsafe \{ OleUninitialize\(\) \};/);
}

function checkCreationContext(source) {
  for (const path of rust(windows)) {
    assert.doesNotMatch(production(source(path)), /\blpCreateParams\b|\*const CREATESTRUCTW\b/, `${path} takes a new window's data from fast::creation: any program can send WM_NCCREATE with an address of its choosing (#19979)`);
  }
  for (const path of windowPaths) {
    const code = production(source(path));
    const waiting = code.indexOf("crate::fast::creation::Creating::from(&raw mut context)");
    assert.ok(waiting > 0 && waiting < code.indexOf("CreateWindowExW("), `${path} leaves the context waiting before it creates the window`);
    assert.match(code, /if msg == WM_NCCREATE \{\s*let context = unsafe \{ crate::fast::creation::take_context\(hwnd\) \};[^;]*else \{\s*return LRESULT\(0\);/, `${path} refuses a WM_NCCREATE that no creation is waiting for`);
  }
}

function checkNonRudeProperty(source) {
  assert.deepEqual(naming(source, "RemovePropW"), [nonRudePath], "RemovePropW fails with ERROR_SUCCESS when the property is absent, which only fast::non_rude tells from an error (#19979)");
}

const changed = (target, from, to) => (path) => {
  if (path !== target) return read(path);
  assert.ok(read(path).includes(from), `${target} still has ${from}`);
  return read(path).replace(from, to);
};

test("the Windows platform leaves OLE only after it has released its COM objects", () => {
  checkOleEndsLast(read);
  for (const source of [
    changed(platformPath, "    _ole: OleApartment,\n}", "    _ole: OleApartment,\n    late: Option<IDropTarget>,\n}"),
    changed(platformPath, "DestroyWindow(self.handle)", "OleUninitialize();\n            DestroyWindow(self.handle)"),
    changed(platformPath, "let ole = OleApartment::new()", "OleInitialize(None)?;\n        let ole = OleApartment::new()"),
  ]) assert.throws(() => checkOleEndsLast(source), assert.AssertionError);
});

test("a new Windows window never reads its data through an address in a message", () => {
  checkCreationContext(read);
  const taken = "let context = unsafe { crate::fast::creation::take_context(hwnd) };";
  for (const path of windowPaths) {
    assert.throws(() => checkCreationContext(changed(path, taken, "let context = unsafe { (*(lparam.0 as *const CREATESTRUCTW)).lpCreateParams.cast::<Context>().as_mut() };")), assert.AssertionError);
    assert.throws(() => checkCreationContext(changed(path, "let _creating = unsafe { crate::fast::creation::Creating::from(&raw mut context) };", "")), assert.AssertionError);
  }
});

test("removing a window property that isn't there is not logged as an error", () => {
  checkNonRudeProperty(read);
  assert.throws(() => checkNonRudeProperty(changed(windowPaths[1], "crate::fast::non_rude::remove_prop(hwnd).log_err();", 'unsafe { RemovePropW(hwnd, w!("NonRudeHWND")) }.log_err();')), assert.AssertionError);
});
