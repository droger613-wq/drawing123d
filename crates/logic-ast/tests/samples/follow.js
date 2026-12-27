d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("f1");
  run.cameraFollow("s_ball", "behind");
  run.step("f2");
  run.stickDrive("s_ball", 300);
  run.step("f3");
  run.showText(run.stick("x"));
});
d123.on("button", { block: "e2", again: "ignore", name: "跳" }, function* (run) {
  run.step("f4");
  run.push("s_ball", "z", 500);
});
d123.on("button", { block: "e3", again: "ignore", name: "跳" }, function* (run) {
  run.step("f5");
  run.cameraStay();
});
