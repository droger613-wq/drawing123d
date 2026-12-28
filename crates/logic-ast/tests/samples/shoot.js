d123.variables({"var1": "分數"});
d123.on("button", { block: "e1", again: "ignore", name: "射" }, function* (run) {
  run.step("s1");
  run.shoot("s_ball", "s_me", 9000);
});
