d123.variables({"var1": "分數"});
d123.on("hit", { block: "e1", again: "ignore", object: "s_ball", other: "s_wall" }, function* (run) {
  run.step("c1");
  run.spawn("s_ball", "@this", 0, 0, 50);
  run.step("p1");
  run.push("@new", "z", 500);
  run.step("d1");
  run.remove("@this");
});
