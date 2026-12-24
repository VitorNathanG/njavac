public class ContinueInSwitch {
    public static void main(String[] args) {
        switch (args.length) {
            case 0:
                continue; // error: NJS0001
        }
    }
}
