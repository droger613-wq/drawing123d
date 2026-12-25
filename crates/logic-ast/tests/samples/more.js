d123.variables({"var1": "分數", "var2": "總和"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s1");
  for (const _ of run.count("var1", 1, 10, 2)) {
    run.step("s2");
    if ((run.getVar("var1") % 3) == 0) {
      run.step("f1");
      yield* run.turn();
      continue;
    }
    run.step("s3");
    if (run.getVar("var1") > 6) {
      run.step("f2");
      break;
    }
    run.step("s4");
    run.addVar("var2", run.getVar("var1"));
    yield* run.turn();
  }
  run.step("s5");
  while (true) {
    run.step("s6");
    run.addVar("var2", run.randomInt(1, 1));
    run.step("s7");
    if (!(run.getVar("var2") < 9)) {
      run.step("f3");
      break;
    }
    yield* run.frame();
  }
  run.step("s8");
  run.showText(run.join("總和 ", Math.ceil(run.constrain(run.getVar("var2") / 4, 0, 100)), Math.floor(2.5)));
});
