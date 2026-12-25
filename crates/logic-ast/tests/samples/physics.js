d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("p1");
  run.setGravity(50);
  run.step("p2");
  run.setBody("s_ball", true);
  run.step("p3");
  run.physics(true);
  run.step("p4");
  run.push("s_ball", "-x", 300);
  run.step("p5");
  run.setVelocity("s_ball", "z", 1000);
});
d123.on("hit", { block: "e2", again: "ignore", object: "s_ball", other: "s_wall" }, function* (run) {
  run.step("p6");
  run.showText(run.speed("s_ball", "all"));
  run.step("p7");
  run.putBack("s_ball");
});
d123.on("ground", { block: "e3", again: "restart", object: "s_ball" }, function* (run) {
  run.step("p8");
  if (run.touching("s_ball", "s_wall") && run.touching("s_ball", "")) {
    run.step("p9");
    run.physics(false);
  }
});
