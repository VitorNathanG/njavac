import static java.sql.Timestamp.from;
import static java.util.Date.from;
public class ImportedHidden {
    public static void main(String[] args) {
        System.out.println(from(null) == null); // error: NJS0001
    }
}
