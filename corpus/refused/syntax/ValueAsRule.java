public class ValueAsRule {
    public static void main(String[] args) {
        switch (args.length) {
            case 1 -> 5; // error: NJS0001
        }
    }
}
