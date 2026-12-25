public class TraceSwitchRules {
    static int divide(int a, int b) {
        return a / b;
    }

    static void run(Integer key) {
        int value = 1;
        switch (key) {
            case 0 ->
                divide(
                    1, key);
            case 1, 2 ->
                throw
                    new RuntimeException("rule");
            default -> {
                value =
                    value / (key - 3);
            }
        }
    }

    public static void main(String[] args) {
        Integer[] keys = {0, 1, 3, null};
        for (int i = 0; i < keys.length; i++) {
            try {
                run(keys[i]);
            } catch (RuntimeException e) {
                e.printStackTrace();
            }
        }
        run(2);
    }
}
