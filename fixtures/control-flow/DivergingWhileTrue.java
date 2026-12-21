public class DivergingWhileTrue {
    public static void main(String[] args) {
        int i = 0;
        while (true) {
            i++;
            System.out.println(i);
            if (i == 3) {
                int boom = 1 / (i - 3);
                System.out.println(boom);
            }
        }
    }
}
