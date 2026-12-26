d123.variables({"var1": "分數", "p1": "n"});
d123.define("factorial", ["p1"], function* (run) {
  run.step("r1");
  if (run.getVar("p1") <= 1) return 1;
  run.step("f1");
  return run.getVar("p1") * (yield* run.call("factorial", [run.getVar("p1") - 1]));
});
d123.define("加分", ["p1"], function* (run) {
  run.step("s1");
  run.addVar("var1", run.getVar("p1"));
  run.step("s2");
  run.setVar("p1", 0);
  run.step("r2");
  if (run.getVar("p1") == 0) return;
  run.step("s3");
  run.addVar("var1", 100);
});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s4");
  run.setVar("p1", 7);
  run.step("k2");
  yield* run.call("加分", [3]);
  run.step("k3");
  yield* run.call("加分", [yield* run.call("factorial", [4])]);
  run.step("s5");
  run.showText(run.join(run.getVar("var1"), " ", run.getVar("p1")));
});
