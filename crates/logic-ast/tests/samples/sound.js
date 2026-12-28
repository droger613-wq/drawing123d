d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s1");
  run.playMusic("happy");
  run.step("s2");
  run.soundVolume("music", 40);
  run.step("s3");
  run.playSound("coin");
  run.step("s4");
  run.stopSound("all");
});
