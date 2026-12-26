d123.variables({"var1": "分數"});
d123.on("start", { block: "e1", again: "ignore" }, function* (run) {
  run.step("s1");
  run.showText(run.join(run.math("ROOT", 16), " ", run.math("SIN", 30), " ", run.angle(0, 2), " ", Math.PI * 2, " ", run.is("PRIME", 7, 0), " ", run.is("DIVISIBLE_BY", 10, 4), " ", run.max(3, run.math("NEG", -8)), " ", ((Math.random() < 2) ? 5 : 6) + 1));
});
