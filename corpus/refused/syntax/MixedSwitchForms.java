public class MixedSwitchForms {
    public static void main(String[] args) {
        switch (args.length) {
            case 1 -> args = null;
            case 2: args = null; // error: NJP0001
        }
    }
}
