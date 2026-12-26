d123.variables({"num": "num", "var1": "分數", "x": "x", "y": "y", "z": "z"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s1");
  run.setVar("var1", ["A", "b", 9]);
  run.step("s2");
  run.listAt(run.getVar("var1"), "REMOVE", "FROM_START", 1);
  run.step("s3");
  run.listSet(run.getVar("var1"), "INSERT", "LAST", 1, "A");
  run.step("s4");
  run.setVar("num", []);
  run.step("s5");
  for (const _ of run.each("x", [3, 12, 9])) {
    run.step("s6");
    run.listSet(run.getVar("num"), "SET", "FROM_START", run.size(run.getVar("num")) + 1, run.getVar("x"));
    yield* run.turn();
  }
  run.step("s7");
  for (let i = 0, n = 2; i < n; i++) {
    run.step("s8");
    run.addVar("y", 1);
    yield* run.turn();
  }
  run.step("s9");
  run.setVar("z", yield* run.ask("幾號？", true));
  run.step("s10");
  run.showText(run.join(run.getVar("var1"), " ", run.size("四個字喔"), " ", run.listFind(run.getVar("var1"), "b", "FIRST"), " ", run.getVar("y"), " ", run.listSort(run.getVar("num"), "NUMERIC", "-1"), " ", run.listMath("AVERAGE", run.getVar("num")) - 3, " ", run.listMath("SUM", run.listRepeat(0, 5)), " ", run.listJoin(run.listReverse(run.listSort(run.getVar("num"), "NUMERIC", "1")), "+"), " ", run.listJoin(run.textSplit("x-y", "-"), " "), " ", run.listPart(run.getVar("num"), "FROM_END", 1, "LAST", 1), " ", run.listMath("MODE", [9, 1, 9]), " ", (run.size(null) === 0), " ", run.listAt([run.getVar("z")], "GET", "FIRST", 1)));
});
