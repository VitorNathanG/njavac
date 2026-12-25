public class SwitchConstantLists {
    static final int TEN = 10;

    static int fallThrough(int key) {
        int sum = 0;
        switch (key) {
            case 0, 1:
                sum += 1;
            case -5, TEN + 1, 1000000:
                sum += 10;
                break;
            case 3:
            case 4, (5):
                sum += 100;
            default:
                sum += 1000;
        }
        return sum;
    }

    static int characters(char key) {
        int sum = 0;
        switch (key) {
            case 'a', 'e', 98 -> sum += 1;
            case '0' + 1, (char) TEN -> sum += 10;
        }
        return sum;
    }

    static int boxed(Integer key) {
        int sum = 0;
        switch (key) {
            case 1, 200 -> sum += 1;
            case (TEN) -> sum += 10;
            case true ? 7 : TEN, (int) 8L -> sum += 100;
            default -> sum += 1000;
        }
        return sum;
    }

    static int strings(String key) {
        int sum = 0;
        switch (key) {
            case "Aa", "x" + TEN:
                sum += 1;
            case "BB", "":
                sum += 10;
        }
        return sum;
    }

    public static void main(String[] args) {
        int[] keys = {0, 1, 2, 3, 4, 5, -5, 11, 1000000};
        for (int i = 0; i < keys.length; i++) {
            System.out.println(keys[i] + ": " + fallThrough(keys[i]));
        }
        System.out.println(characters('a') + " " + characters('b') + " " + characters('e'));
        System.out.println(characters('1') + " " + characters('\n') + " " + characters('0'));
        System.out.println(boxed(1) + " " + boxed(200) + " " + boxed(10) + " " + boxed(7) + " " + boxed(8) + " " + boxed(9));
        System.out.println(strings("Aa") + " " + strings("x10") + " " + strings("BB") + " " + strings("") + " " + strings("b"));
    }
}
