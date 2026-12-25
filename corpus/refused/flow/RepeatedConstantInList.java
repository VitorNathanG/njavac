public class RepeatedConstantInList {
    public static void main(String[] args) {
        switch (args.length) {
            case 1, 2, 1 -> args = null; // error: NJS0001
        }
    }
}
