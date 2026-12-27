d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("f1");
  run.firstPerson("s_me", 1500);
});
