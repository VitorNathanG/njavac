public class AndOrIf {
    public static void main(String[] args) {
        int a = 1;
        int b = 2;
        int c = 3;
        int d = 4;
        if (a < b && c < d) { System.out.println(1); } else { System.out.println(-1); }
        if (a < b && c > d) { System.out.println(2); } else { System.out.println(-2); }
        if (a > b && c < d) { System.out.println(3); } else { System.out.println(-3); }
        if (a > b && c > d) { System.out.println(4); } else { System.out.println(-4); }
        if (a > b && (1 / 0 == 0)) { System.out.println(5); } else { System.out.println(-5); }
        if (a < b || c < d) { System.out.println(6); } else { System.out.println(-6); }
        if (a < b || c > d) { System.out.println(7); } else { System.out.println(-7); }
        if (a > b || c < d) { System.out.println(8); } else { System.out.println(-8); }
        if (a > b || c > d) { System.out.println(9); } else { System.out.println(-9); }
        if (a < b || (1 / 0 == 0)) { System.out.println(10); } else { System.out.println(-10); }
    }
}
