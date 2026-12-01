// Cholesky factorization with a reusable triangular solve.
export function factorSPD(a, message = "矩阵失去正定性") {
  const n = a.length,
    l = Array.from({ length: n }, () => new Float64Array(n));
  for (let i = 0; i < n; i++)
    for (let j = 0; j <= i; j++) {
      let s = a[i][j];
      for (let k = 0; k < j; k++) s -= l[i][k] * l[j][k];
      if (i === j && (!(s > 0) || !Number.isFinite(s)))
        throw RangeError(message);
      l[i][j] = i === j ? Math.sqrt(s) : s / l[j][j];
    }
  return (rhs) => {
    const x = Float64Array.from(rhs);
    for (let i = 0; i < n; i++) {
      for (let k = 0; k < i; k++) x[i] -= l[i][k] * x[k];
      x[i] /= l[i][i];
    }
    for (let i = n - 1; i >= 0; i--) {
      for (let k = i + 1; k < n; k++) x[i] -= l[k][i] * x[k];
      x[i] /= l[i][i];
    }
    return x;
  };
}
