public class SwitchOverWrapper {
    static void m(Integer i) {
        switch (i) { // error: NJS1001
            case 1:
        }
    }
}
