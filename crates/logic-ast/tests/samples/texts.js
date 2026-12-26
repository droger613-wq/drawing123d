d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s1");
  run.setVar("var1", "hello");
  run.step("s2");
  run.appendText("var1", " world!");
  run.step("s3");
  run.showText(run.join(run.textCase(run.getVar("var1"), "TITLECASE"), " ", run.size(run.getVar("var1")), " ", (run.size(run.getVar("var1")) === 0), " ", run.textFind(run.getVar("var1"), "o", "FIRST"), " ", run.textFind(run.getVar("var1"), "o", "LAST"), " ", run.textCase(run.textAt(run.getVar("var1"), "FIRST", 1), "UPPERCASE"), " ", run.textPart(run.getVar("var1"), "FROM_START", 4, "FROM_START", 5), " ", run.textCase(run.textPart(run.getVar("var1"), "FIRST", 1, "FROM_END", 8), "UPPERCASE"), " ", run.textTrim("  hi ", "BOTH"), " ", run.textCount(run.getVar("var1"), "l"), " ", run.textReplace("Hello", "l", "x"), " ", run.textReverse("abc")));
});
d123.on("key", { block: "e2", again: "ignore", key: "A" }, function* (run) {
  run.step("s4");
  run.setVar("var1", yield* run.ask("你是誰？", false));
});
