public class WideCompare {
    public static void main(String[] args) {
        long lLo = 3_000_000_003L;
        long lEq = 5_000_000_005L;
        long lEq2 = 5_000_000_005L;
        if (lLo < lEq) { System.out.println(1); } else { System.out.println(-1); }
        if (lEq < lEq2) { System.out.println(2); } else { System.out.println(-2); }
        if (lEq < lLo) { System.out.println(3); } else { System.out.println(-3); }
        if (lLo <= lEq) { System.out.println(4); } else { System.out.println(-4); }
        if (lEq <= lEq2) { System.out.println(5); } else { System.out.println(-5); }
        if (lEq <= lLo) { System.out.println(6); } else { System.out.println(-6); }
        if (lLo > lEq) { System.out.println(7); } else { System.out.println(-7); }
        if (lEq > lEq2) { System.out.println(8); } else { System.out.println(-8); }
        if (lEq > lLo) { System.out.println(9); } else { System.out.println(-9); }
        if (lLo >= lEq) { System.out.println(10); } else { System.out.println(-10); }
        if (lEq >= lEq2) { System.out.println(11); } else { System.out.println(-11); }
        if (lEq >= lLo) { System.out.println(12); } else { System.out.println(-12); }
        if (lLo == lEq) { System.out.println(13); } else { System.out.println(-13); }
        if (lEq == lEq2) { System.out.println(14); } else { System.out.println(-14); }
        if (lEq == lLo) { System.out.println(15); } else { System.out.println(-15); }
        if (lLo != lEq) { System.out.println(16); } else { System.out.println(-16); }
        if (lEq != lEq2) { System.out.println(17); } else { System.out.println(-17); }
        if (lEq != lLo) { System.out.println(18); } else { System.out.println(-18); }
        float f = 1.5f;
        float fEq = 1.5f;
        float fHi = 2.0f;
        float fn = 0.0f / 0.0f;
        float fPosInf = 1.0f / 0.0f;
        float fNegInf = -1.0f / 0.0f;
        if (f < fHi) { System.out.println(20); } else { System.out.println(-20); }
        if (f < fEq) { System.out.println(21); } else { System.out.println(-21); }
        if (fHi < f) { System.out.println(22); } else { System.out.println(-22); }
        if (f <= fHi) { System.out.println(23); } else { System.out.println(-23); }
        if (f <= fEq) { System.out.println(24); } else { System.out.println(-24); }
        if (fHi <= f) { System.out.println(25); } else { System.out.println(-25); }
        if (f > fHi) { System.out.println(26); } else { System.out.println(-26); }
        if (f > fEq) { System.out.println(27); } else { System.out.println(-27); }
        if (fHi > f) { System.out.println(28); } else { System.out.println(-28); }
        if (f >= fHi) { System.out.println(29); } else { System.out.println(-29); }
        if (f >= fEq) { System.out.println(30); } else { System.out.println(-30); }
        if (fHi >= f) { System.out.println(31); } else { System.out.println(-31); }
        if (f == fHi) { System.out.println(32); } else { System.out.println(-32); }
        if (f == fEq) { System.out.println(33); } else { System.out.println(-33); }
        if (fHi == f) { System.out.println(34); } else { System.out.println(-34); }
        if (f != fHi) { System.out.println(35); } else { System.out.println(-35); }
        if (f != fEq) { System.out.println(36); } else { System.out.println(-36); }
        if (fHi != f) { System.out.println(37); } else { System.out.println(-37); }
        if (fn < fHi) { System.out.println(38); } else { System.out.println(-38); }
        if (fn <= fHi) { System.out.println(39); } else { System.out.println(-39); }
        if (fn > f) { System.out.println(40); } else { System.out.println(-40); }
        if (fn >= f) { System.out.println(41); } else { System.out.println(-41); }
        if (fn == fn) { System.out.println(42); } else { System.out.println(-42); }
        if (fn != fn) { System.out.println(43); } else { System.out.println(-43); }
        if (fNegInf < fPosInf) { System.out.println(44); } else { System.out.println(-44); }
        double d = 2.5;
        double dEq = 2.5;
        double dHi = 9.0;
        double dn = 0.0 / 0.0;
        double dPosInf = 1.0 / 0.0;
        double dNegInf = -1.0 / 0.0;
        if (d < dHi) { System.out.println(50); } else { System.out.println(-50); }
        if (d < dEq) { System.out.println(51); } else { System.out.println(-51); }
        if (dHi < d) { System.out.println(52); } else { System.out.println(-52); }
        if (d <= dHi) { System.out.println(53); } else { System.out.println(-53); }
        if (d <= dEq) { System.out.println(54); } else { System.out.println(-54); }
        if (dHi <= d) { System.out.println(55); } else { System.out.println(-55); }
        if (d > dHi) { System.out.println(56); } else { System.out.println(-56); }
        if (d > dEq) { System.out.println(57); } else { System.out.println(-57); }
        if (dHi > d) { System.out.println(58); } else { System.out.println(-58); }
        if (d >= dHi) { System.out.println(59); } else { System.out.println(-59); }
        if (d >= dEq) { System.out.println(60); } else { System.out.println(-60); }
        if (dHi >= d) { System.out.println(61); } else { System.out.println(-61); }
        if (d == dHi) { System.out.println(62); } else { System.out.println(-62); }
        if (d == dEq) { System.out.println(63); } else { System.out.println(-63); }
        if (dHi == d) { System.out.println(64); } else { System.out.println(-64); }
        if (d != dHi) { System.out.println(65); } else { System.out.println(-65); }
        if (d != dEq) { System.out.println(66); } else { System.out.println(-66); }
        if (dHi != d) { System.out.println(67); } else { System.out.println(-67); }
        if (dn < dHi) { System.out.println(68); } else { System.out.println(-68); }
        if (dn <= dHi) { System.out.println(69); } else { System.out.println(-69); }
        if (dn > d) { System.out.println(70); } else { System.out.println(-70); }
        if (dn >= d) { System.out.println(71); } else { System.out.println(-71); }
        if (dn == dn) { System.out.println(72); } else { System.out.println(-72); }
        if (dn != dn) { System.out.println(73); } else { System.out.println(-73); }
        if (dNegInf < dPosInf) { System.out.println(74); } else { System.out.println(-74); }
    }
}
