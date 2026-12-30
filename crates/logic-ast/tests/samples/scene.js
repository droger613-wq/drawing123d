d123.variables({"var1": "分數"});
d123.on("zone", { block: "e1", again: "ignore", object: "s_me", zone: "z_door", inside: true }, function* (run) {
  run.step("g1");
  run.goScene("scene_1/en_south", 0.5);
});
d123.on("zone", { block: "e2", again: "restart", object: "s_me", zone: "z_door", inside: false }, function* (run) {
  run.step("g2");
  run.goScene("main", 0);
});
