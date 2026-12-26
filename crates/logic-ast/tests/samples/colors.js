d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s1");
  run.setVar("var1", run.colorRgb(100, 50, -5));
  run.step("s2");
  run.paint("s_lamp", run.colorBlend(run.getVar("var1"), "#3333ff", 0.25));
  run.step("s3");
  run.showText(run.getVar("var1"));
  run.step("s4");
  run.paint("s_lamp", run.colorRandom());
});
