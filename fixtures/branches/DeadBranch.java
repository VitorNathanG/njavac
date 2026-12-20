public class DeadBranch {
    public static void main(String[] args) {
        int x = 5;
        if (false) { x = 9; }
        System.out.println(x);
        if (true) { x = 1; } else { x = 2; }
        System.out.println(x);
        if (false) { x = 3; } else { x = 4; }
        System.out.println(x);
        if (1 < 2) { x = 6; }
        System.out.println(x);
        if (2 < 1) { x = 7; }
        System.out.println(x);
        boolean c = 3 == 3;
        System.out.println(c);
    }
}
