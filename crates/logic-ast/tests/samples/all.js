d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s1");
  run.setVar("var1", (1 + -2) * Math.pow(run.getVar("var1"), 2));
  run.step("s2");
  for (let i = 0, n = 3; i < n; i++) {
    run.step("s3");
    run.addVar("var1", 1);
    yield* run.turn();
  }
  run.step("s4");
  while (!((run.getVar("var1") >= 10) || (run.getVar("var1") == 5))) {
    run.step("s5");
    run.addVar("var1", 1);
    yield* run.frame();
  }
  run.step("s6");
  while (run.getVar("var1") < 12) {
    run.step("s7");
    run.addVar("var1", 1);
    yield* run.frame();
  }
  run.step("s8");
  run.broadcast("開燈");
  run.step("s9");
  run.showText("\u003c/script>\"完成\"\\");
});
d123.on("message", { block: "e2", again: "restart", message: "開燈" }, function* (run) {
  run.step("p1");
  run.setColor("s_lamp", "#f5c518");
  run.step("p2");
  run.show("s_lamp", true);
  run.step("p3");
  yield* run.playClip("clip_1", true);
  run.step("p4");
  run.stopClip();
  run.step("p5");
  if (run.getVar("var1") != 0) {
    run.step("p6");
    run.setDrag("s_door", false);
  } else if (run.getVar("var1") <= 0) {
    run.step("p7");
    yield* run.goHome();
  } else {
    run.step("p8");
    yield* run.playClip("clip_1", false);
  }
});
d123.on("dragStart", { block: "e3", again: "ignore", object: "s_door" }, function* (run) {
  run.step("q1");
  run.show("s_lamp", false);
});
d123.on("dragEnd", { block: "e4", again: "ignore", object: "s_door" }, function* (run) {
  run.step("q2");
  yield* run.goHome();
});
d123.on("key", { block: "e5", again: "ignore", key: "Space" }, function* (run) {
  run.step("q3");
  yield* run.goHome();
});
d123.on("every", { block: "e6", again: "ignore", seconds: 0.5 }, function* (run) {
  run.step("q4");
  yield* run.goHome();
});
