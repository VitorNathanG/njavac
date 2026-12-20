public class CmpAllOps {
    public static void main(String[] args) {
        int lo = -2147483648;
        int mid = 5;
        int eq = 5;
        int hi = 2147483647;
        if (lo < hi) { System.out.println(1); } else { System.out.println(-1); }
        if (mid < eq) { System.out.println(2); } else { System.out.println(-2); }
        if (hi < lo) { System.out.println(3); } else { System.out.println(-3); }
        if (lo <= hi) { System.out.println(4); } else { System.out.println(-4); }
        if (mid <= eq) { System.out.println(5); } else { System.out.println(-5); }
        if (hi <= lo) { System.out.println(6); } else { System.out.println(-6); }
        if (hi > lo) { System.out.println(7); } else { System.out.println(-7); }
        if (mid > eq) { System.out.println(8); } else { System.out.println(-8); }
        if (lo > hi) { System.out.println(9); } else { System.out.println(-9); }
        if (hi >= lo) { System.out.println(10); } else { System.out.println(-10); }
        if (mid >= eq) { System.out.println(11); } else { System.out.println(-11); }
        if (lo >= hi) { System.out.println(12); } else { System.out.println(-12); }
        if (mid == eq) { System.out.println(13); } else { System.out.println(-13); }
        if (lo == hi) { System.out.println(14); } else { System.out.println(-14); }
        if (mid != eq) { System.out.println(15); } else { System.out.println(-15); }
        if (lo != hi) { System.out.println(16); } else { System.out.println(-16); }
    }
}
